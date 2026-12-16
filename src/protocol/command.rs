//! Command names and independent lifecycle classifications; no dispatch engine.
use super::Command;

/// Dispatch ownership only; independent from mutation and receipt semantics.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CommandRoute {
    Database,
    Runtime,
    StatusProjection,
}
pub(crate) enum ObservationCancellation {
    Drop,
    Finish,
    FileReader,
}
pub(crate) trait CommandPolicy {
    fn route(&self) -> CommandRoute;
    fn requires_receipt(&self) -> bool;
    fn observation_cancellation(&self) -> ObservationCancellation;
    fn runtime_cancellable(&self) -> bool;
    fn runtime_allowed_while_stopping(&self) -> bool;
    fn changes_context(&self) -> bool;
}

impl CommandPolicy for Command {
    fn route(&self) -> CommandRoute {
        match self {
            Self::DraftImage(_) => CommandRoute::Database,
            Self::DraftSubmit(_) => CommandRoute::Database,
            Self::DraftRestore(_) => CommandRoute::Database,
            Self::DraftGet(_) => CommandRoute::Database,
            Self::DraftList(_) => CommandRoute::Database,
            Self::DraftSave(_) => CommandRoute::Database,
            Self::OwnerShutdown(_) => CommandRoute::Database,
            Self::Status(a) => {
                if a.memory {
                    CommandRoute::Runtime
                } else {
                    CommandRoute::StatusProjection
                }
            }
            Self::ModelList(_) => CommandRoute::Runtime,
            Self::ThreadList(_) | Self::ThreadActive(_) => CommandRoute::Database,
            Self::ThreadGet(_) => CommandRoute::Database,
            Self::ThreadSize(_) => CommandRoute::Runtime,
            Self::LayerAdd(_) => CommandRoute::Runtime,
            Self::LayerList(_) => CommandRoute::Runtime,
            Self::LayerGet(_) | Self::LayerRead(_) => CommandRoute::Runtime,
            Self::LayerUpdate(_) => CommandRoute::Runtime,
            Self::LayerRemove(_) => CommandRoute::Runtime,
            Self::ThreadBranches(_) => CommandRoute::Database,
            Self::UsageGet(_) => CommandRoute::Database,
            Self::CompactList(_) => CommandRoute::Database,
            Self::CompactPreview(_) => CommandRoute::Database,
            Self::ShellList(_) => CommandRoute::Database,
            Self::ThreadImport(_) => CommandRoute::Database,
            Self::ThreadCreate(_) => CommandRoute::Database,
            Self::ThreadFork(_) => CommandRoute::Database,
            Self::ThreadDelete(_) => CommandRoute::Runtime,
            Self::ThreadDeleteSet(_) => CommandRoute::Runtime,
            Self::ThreadDeletePreview(_) => CommandRoute::Database,
            Self::ThreadDeleteSetPreview(_) => CommandRoute::Database,
            Self::ThreadPrune(_) => CommandRoute::Database,
            Self::ThreadRewind(_) => CommandRoute::Database,
            Self::ThreadArchive(_) => CommandRoute::Database,
            Self::ThreadUnarchive(_) => CommandRoute::Database,
            Self::ThreadTag(_) => CommandRoute::Database,
            Self::ArtifactAdd(_) => CommandRoute::Database,
            Self::ArtifactUpdate(_) => CommandRoute::Database,
            Self::ArtifactList(_) => CommandRoute::Database,
            Self::ArtifactGet(_) => CommandRoute::Database,
            Self::ArtifactRemove(_) => CommandRoute::Database,
            Self::ServiceAdd(_) => CommandRoute::Database,
            Self::ServiceList(_) => CommandRoute::Database,
            Self::ServiceGet(_) => CommandRoute::Database,
            Self::ServiceSet(_) => CommandRoute::Database,
            Self::ServiceEndpoint(_) => CommandRoute::Runtime,
            Self::ServiceStart(_) => CommandRoute::Database,
            Self::ServiceStop(_) => CommandRoute::Runtime,
            Self::ServiceRemove(_) => CommandRoute::Runtime,
            Self::ContextAdd(_) => CommandRoute::Database,
            Self::ContextList(_) => CommandRoute::Database,
            Self::ContextGet(_) => CommandRoute::Database,
            Self::ContextSet(_) => CommandRoute::Database,
            Self::ContextRemove(_) => CommandRoute::Database,
            Self::ScheduleAdd(_) => CommandRoute::Database,
            Self::ScheduleSet(_) => CommandRoute::Database,
            Self::ScheduleEnable(_) => CommandRoute::Database,
            Self::ScheduleDisable(_) => CommandRoute::Database,
            Self::ScheduleRemove(_) => CommandRoute::Runtime,
            Self::ScheduleList(_) => CommandRoute::Database,
            Self::ThreadTags(_) => CommandRoute::Database,
            Self::ThreadCwds(_) => CommandRoute::Database,
            Self::ThreadSet(_) => CommandRoute::Database,
            Self::MessageReply(_) | Self::MessageIgnore(_) => CommandRoute::Database,
            Self::MessageSend(_) => CommandRoute::Database,
            Self::MessageAsk(_) => CommandRoute::Database,
            Self::MessageCancel(_) => CommandRoute::Database,
            Self::MessageGet(_) => CommandRoute::Database,
            Self::MessageList(_) => CommandRoute::Database,
            Self::MessagePending(_) => CommandRoute::Database,
            Self::MessageRecipients(_) => CommandRoute::Database,
            Self::IdResolve(_) => CommandRoute::Database,
            Self::OperationGet(_) => CommandRoute::Database,
            Self::OperationCancel(_) => CommandRoute::Runtime,
            Self::RunGet(_) => CommandRoute::Database,
            Self::RunList(_) => CommandRoute::Database,
            Self::RunRetry(_) => CommandRoute::Database,
            Self::RunStop(_) => CommandRoute::Database,
            Self::TurnInterrupt(_) => CommandRoute::Runtime,
            Self::ShellBackground(_) => CommandRoute::Runtime,
            Self::TurnGet(_) => CommandRoute::Database,
            Self::TurnList(_) => CommandRoute::Database,
            Self::Wait(_) => CommandRoute::Runtime,
            Self::EventsWait(_) => CommandRoute::Runtime,
            Self::HistoryList(_) => CommandRoute::Database,
            Self::HistoryWindow(_)
            | Self::HistoryPendingCohort(_)
            | Self::OutputsWindow(_)
            | Self::ConversationObserve(_) => CommandRoute::Database,
            Self::HistoryRecall(_) => CommandRoute::Database,
            Self::HistoryReceived(_) => CommandRoute::Database,
            Self::FileRead(_) => CommandRoute::Runtime,
            Self::HistoryRead(_) => CommandRoute::Database,
            Self::HistorySearch(_) => CommandRoute::Runtime,
            Self::HistoryExport(_) => CommandRoute::Database,
            Self::HistoryRelations(_) => CommandRoute::Database,
            Self::ShellGet(_) => CommandRoute::Runtime,
            Self::ShellRead(_) => CommandRoute::Runtime,
            Self::ShellWrite(_) => CommandRoute::Runtime,
            Self::ShellEof(_) => CommandRoute::Runtime,
            Self::ShellStop(_) => CommandRoute::Runtime,
            Self::AttachmentAdd(_) => CommandRoute::Database,
            Self::AttachmentList(_) => CommandRoute::Database,
            Self::AttachmentReload(_) => CommandRoute::Runtime,
            Self::AttachmentRemove(_) => CommandRoute::Database,
            Self::Compact(_) => CommandRoute::Database,
            Self::ContextEdit(_) => CommandRoute::Database,
            Self::IndexStatus(_) => CommandRoute::Runtime,
            Self::IndexPreview(_) => CommandRoute::Runtime,
            Self::IndexBackfill(_) => CommandRoute::Runtime,
            Self::IndexRetry(_) => CommandRoute::Runtime,
            Self::IndexRebuild(_) => CommandRoute::Runtime,
            Self::IndexProbe(_) => CommandRoute::Runtime,
            Self::IndexShrink(_) => CommandRoute::Runtime,
            Self::IndexRemove(_) => CommandRoute::Runtime,
            Self::StorageStatus(_) => CommandRoute::Runtime,
            Self::StorageCollect(_) => CommandRoute::Runtime,
            Self::ConfigGet(_) => CommandRoute::Runtime,
            Self::ConfigSet(_) => CommandRoute::Runtime,
            Self::ConfigAdopt(_) => CommandRoute::Runtime,
            Self::DocsSourceGet(_) => CommandRoute::Runtime,
            Self::DocsSourceList(_) => CommandRoute::Runtime,
            Self::DocsSourceUpdate(_) => CommandRoute::Runtime,
            Self::DocsSourceAdd(_) => CommandRoute::Runtime,
            Self::DocsSourceRemove(_) => CommandRoute::Runtime,
            Self::CredentialsSet(_) => CommandRoute::Runtime,
            Self::CredentialsClear(_) => CommandRoute::Runtime,
            Self::ConnectionTest(_)
            | Self::AgentTurnWait(_)
            | Self::AgentCheckFinish(_)
            | Self::AgentProcessIssue(_)
            | Self::AgentProcessRetire(_)
            | Self::AgentTurnAppend(_)
            | Self::AgentTurnStart(_)
            | Self::AgentBackgroundReport(_)
            | Self::AgentTurnFinish(_) => CommandRoute::Runtime,
        }
    }
    /// Observations are evaluated afresh and never consume durable receipts.
    /// Wait remains stateful: it owns registration and changes caller activity.
    fn requires_receipt(&self) -> bool {
        match self {
            Self::OperationCancel(_)
            | Self::AgentTurnWait(_)
            | Self::AgentCheckFinish(_)
            | Self::AgentProcessIssue(_)
            | Self::AgentProcessRetire(_)
            | Self::AgentTurnAppend(_)
            | Self::AgentTurnStart(_)
            | Self::AgentBackgroundReport(_)
            | Self::AgentTurnFinish(_) => false,
            Self::DraftImage(args) => matches!(args.action, super::DraftImageAction::Commit { .. }),
            _ => !self.is_read_only(),
        }
    }
    fn observation_cancellation(&self) -> ObservationCancellation {
        match self {
            Self::FileRead(_) => ObservationCancellation::FileReader,
            _ if self.runtime_cancellable() => ObservationCancellation::Drop,
            _ => ObservationCancellation::Finish,
        }
    }
    /// May owner shutdown drop the runtime action before receipt finalization?
    fn runtime_cancellable(&self) -> bool {
        match self {
            Self::AgentTurnWait(args) => args.attempt_id.is_some(),
            Self::AgentCheckFinish(_)
            | Self::AgentProcessIssue(_)
            | Self::AgentProcessRetire(_)
            | Self::AgentTurnAppend(_)
            | Self::AgentTurnStart(_)
            | Self::AgentBackgroundReport(_)
            | Self::AgentTurnFinish(_) => false,
            Self::LayerList(_) | Self::LayerGet(_) | Self::LayerRead(_) => true,
            Self::LayerAdd(_) | Self::LayerUpdate(_) | Self::LayerRemove(_) => false,
            Self::DraftSave(_)
            | Self::DraftGet(_)
            | Self::DraftList(_)
            | Self::DraftRestore(_)
            | Self::DraftSubmit(_) => false,
            Self::ArtifactAdd(_)
            | Self::ArtifactUpdate(_)
            | Self::ArtifactRemove(_)
            | Self::ContextAdd(_)
            | Self::ContextSet(_)
            | Self::ContextRemove(_)
            | Self::ScheduleAdd(_)
            | Self::ScheduleSet(_)
            | Self::ScheduleEnable(_)
            | Self::ScheduleDisable(_)
            | Self::ScheduleRemove(_)
            | Self::ServiceSet(_)
            | Self::ServiceAdd(_)
            | Self::ServiceStart(_)
            | Self::ServiceStop(_)
            | Self::ServiceRemove(_) => false,
            Self::Status(a) => a.memory,
            Self::ModelList(_)
            | Self::ServiceEndpoint(_)
            | Self::IndexPreview(_)
            | Self::HistorySearch(_)
            | Self::ThreadSize(_)
            | Self::ShellGet(_)
            | Self::ShellRead(_)
            | Self::AttachmentReload(_)
            | Self::EventsWait(_)
            | Self::IndexBackfill(_)
            | Self::IndexRetry(_)
            | Self::IndexRebuild(_)
            | Self::IndexProbe(_)
            | Self::IndexShrink(_)
            | Self::IndexRemove(_)
            | Self::StorageStatus(_)
            | Self::StorageCollect(_)
            | Self::ConnectionTest(_)
            | Self::DocsSourceGet(_)
            | Self::DocsSourceList(_)
            | Self::ConfigGet(_) => true,
            Self::FileRead(_) => false,
            Self::TurnInterrupt(_) | Self::ShellBackground(_) => false,
            Self::DraftImage(_) => false,
            Self::OwnerShutdown(_)
            | Self::ThreadList(_)
            | Self::ThreadActive(_)
            | Self::ThreadGet(_)
            | Self::ThreadBranches(_)
            | Self::ArtifactList(_)
            | Self::ArtifactGet(_)
            | Self::ContextList(_)
            | Self::ContextGet(_)
            | Self::ScheduleList(_)
            | Self::ServiceList(_)
            | Self::ServiceGet(_)
            | Self::ThreadTags(_)
            | Self::ThreadCwds(_)
            | Self::CompactList(_)
            | Self::CompactPreview(_)
            | Self::ShellList(_)
            | Self::UsageGet(_)
            | Self::ThreadImport(_)
            | Self::ThreadCreate(_)
            | Self::ThreadFork(_)
            | Self::ThreadDelete(_)
            | Self::ThreadDeleteSet(_)
            | Self::ThreadDeletePreview(_)
            | Self::ThreadDeleteSetPreview(_)
            | Self::ThreadPrune(_)
            | Self::ThreadRewind(_)
            | Self::ThreadArchive(_)
            | Self::ThreadTag(_)
            | Self::ThreadUnarchive(_)
            | Self::ThreadSet(_)
            | Self::MessageReply(_)
            | Self::MessageIgnore(_)
            | Self::MessageSend(_)
            | Self::MessageAsk(_)
            | Self::MessageCancel(_)
            | Self::MessageGet(_)
            | Self::MessageList(_)
            | Self::MessageRecipients(_)
            | Self::MessagePending(_)
            | Self::IdResolve(_)
            | Self::OperationGet(_)
            | Self::OperationCancel(_)
            | Self::RunGet(_)
            | Self::RunList(_)
            | Self::RunRetry(_)
            | Self::RunStop(_)
            | Self::TurnGet(_)
            | Self::TurnList(_)
            | Self::Wait(_)
            | Self::HistoryList(_)
            | Self::HistoryWindow(_)
            | Self::HistoryPendingCohort(_)
            | Self::OutputsWindow(_)
            | Self::ConversationObserve(_)
            | Self::HistoryRecall(_)
            | Self::HistoryReceived(_)
            | Self::HistoryRead(_)
            | Self::HistoryExport(_)
            | Self::HistoryRelations(_)
            | Self::ShellWrite(_)
            | Self::ShellEof(_)
            | Self::ShellStop(_)
            | Self::AttachmentAdd(_)
            | Self::AttachmentList(_)
            | Self::AttachmentRemove(_)
            | Self::Compact(_)
            | Self::ContextEdit(_)
            | Self::IndexStatus(_)
            | Self::DocsSourceUpdate(_)
            | Self::DocsSourceAdd(_)
            | Self::DocsSourceRemove(_)
            | Self::ConfigSet(_)
            | Self::ConfigAdopt(_)
            | Self::CredentialsSet(_)
            | Self::CredentialsClear(_) => false,
        }
    }
    /// Late runtime cleanup allowed after cancellation; not the IPC reserved lane.
    fn runtime_allowed_while_stopping(&self) -> bool {
        match self {
            Self::AgentTurnWait(_)
            | Self::AgentCheckFinish(_)
            | Self::AgentProcessIssue(_)
            | Self::AgentProcessRetire(_)
            | Self::AgentTurnAppend(_)
            | Self::AgentTurnStart(_)
            | Self::AgentBackgroundReport(_)
            | Self::AgentTurnFinish(_) => false,
            Self::LayerList(_) | Self::LayerGet(_) | Self::LayerRead(_) => true,
            Self::LayerAdd(_) | Self::LayerUpdate(_) | Self::LayerRemove(_) => false,
            Self::DraftSave(_)
            | Self::DraftGet(_)
            | Self::DraftList(_)
            | Self::DraftRestore(_)
            | Self::DraftSubmit(_) => false,
            Self::ArtifactAdd(_)
            | Self::ArtifactUpdate(_)
            | Self::ArtifactRemove(_)
            | Self::ContextAdd(_)
            | Self::ContextSet(_)
            | Self::ContextRemove(_)
            | Self::ScheduleAdd(_)
            | Self::ScheduleSet(_)
            | Self::ScheduleEnable(_)
            | Self::ScheduleDisable(_)
            | Self::ScheduleRemove(_)
            | Self::ServiceSet(_)
            | Self::ServiceAdd(_)
            | Self::ServiceStart(_)
            | Self::ServiceStop(_)
            | Self::ServiceRemove(_) => false,
            Self::TurnInterrupt(_) | Self::ShellBackground(_) => false,
            Self::ShellEof(_) | Self::ShellStop(_) => true,
            Self::DraftImage(_) => false,
            Self::OwnerShutdown(_)
            | Self::Status(_)
            | Self::ModelList(_)
            | Self::ThreadList(_)
            | Self::ThreadActive(_)
            | Self::ThreadGet(_)
            | Self::ThreadBranches(_)
            | Self::ArtifactList(_)
            | Self::ArtifactGet(_)
            | Self::ServiceEndpoint(_)
            | Self::ContextList(_)
            | Self::ContextGet(_)
            | Self::ScheduleList(_)
            | Self::ServiceList(_)
            | Self::ServiceGet(_)
            | Self::ThreadTags(_)
            | Self::ThreadCwds(_)
            | Self::CompactList(_)
            | Self::CompactPreview(_)
            | Self::ShellList(_)
            | Self::UsageGet(_)
            | Self::ThreadImport(_)
            | Self::ThreadCreate(_)
            | Self::ThreadFork(_)
            | Self::ThreadDelete(_)
            | Self::ThreadDeleteSet(_)
            | Self::ThreadDeletePreview(_)
            | Self::ThreadDeleteSetPreview(_)
            | Self::ThreadPrune(_)
            | Self::ThreadRewind(_)
            | Self::ThreadArchive(_)
            | Self::ThreadTag(_)
            | Self::ThreadUnarchive(_)
            | Self::ThreadSet(_)
            | Self::MessageReply(_)
            | Self::MessageIgnore(_)
            | Self::MessageSend(_)
            | Self::MessageAsk(_)
            | Self::MessageCancel(_)
            | Self::MessageGet(_)
            | Self::MessageList(_)
            | Self::MessageRecipients(_)
            | Self::MessagePending(_)
            | Self::IdResolve(_)
            | Self::OperationGet(_)
            | Self::OperationCancel(_)
            | Self::RunGet(_)
            | Self::RunList(_)
            | Self::RunRetry(_)
            | Self::RunStop(_)
            | Self::TurnGet(_)
            | Self::TurnList(_)
            | Self::Wait(_)
            | Self::EventsWait(_)
            | Self::HistoryList(_)
            | Self::HistoryWindow(_)
            | Self::HistoryPendingCohort(_)
            | Self::OutputsWindow(_)
            | Self::ConversationObserve(_)
            | Self::HistoryRecall(_)
            | Self::HistoryReceived(_)
            | Self::FileRead(_)
            | Self::HistoryRead(_)
            | Self::HistorySearch(_)
            | Self::ThreadSize(_)
            | Self::HistoryExport(_)
            | Self::HistoryRelations(_)
            | Self::ShellGet(_)
            | Self::ShellRead(_)
            | Self::ShellWrite(_)
            | Self::AttachmentAdd(_)
            | Self::AttachmentReload(_)
            | Self::AttachmentList(_)
            | Self::AttachmentRemove(_)
            | Self::Compact(_)
            | Self::ContextEdit(_)
            | Self::IndexStatus(_)
            | Self::IndexPreview(_)
            | Self::IndexBackfill(_)
            | Self::IndexRetry(_)
            | Self::IndexRebuild(_)
            | Self::IndexProbe(_)
            | Self::IndexShrink(_)
            | Self::IndexRemove(_)
            | Self::StorageStatus(_)
            | Self::StorageCollect(_)
            | Self::DocsSourceGet(_)
            | Self::DocsSourceList(_)
            | Self::ConfigGet(_)
            | Self::ConnectionTest(_)
            | Self::DocsSourceUpdate(_)
            | Self::DocsSourceAdd(_)
            | Self::DocsSourceRemove(_)
            | Self::ConfigSet(_)
            | Self::ConfigAdopt(_)
            | Self::CredentialsSet(_)
            | Self::CredentialsClear(_) => false,
        }
    }
    /// Must finish admission before the graceful-shutdown context capture?
    fn changes_context(&self) -> bool {
        match self {
            Self::AgentTurnWait(_)
            | Self::AgentCheckFinish(_)
            | Self::AgentProcessIssue(_)
            | Self::AgentProcessRetire(_)
            | Self::AgentTurnAppend(_)
            | Self::AgentTurnStart(_)
            | Self::AgentBackgroundReport(_)
            | Self::AgentTurnFinish(_) => false,
            Self::LayerList(_) | Self::LayerGet(_) | Self::LayerRead(_) => false,
            Self::LayerAdd(_) | Self::LayerUpdate(_) | Self::LayerRemove(_) => true,
            Self::DraftSave(_) | Self::DraftGet(_) | Self::DraftList(_) | Self::DraftRestore(_) => {
                false
            }
            Self::DraftSubmit(_) => true,
            Self::ArtifactAdd(_)
            | Self::ArtifactUpdate(_)
            | Self::ArtifactRemove(_)
            | Self::ContextAdd(_)
            | Self::ContextSet(_)
            | Self::ContextRemove(_)
            | Self::ScheduleAdd(_)
            | Self::ScheduleSet(_)
            | Self::ScheduleEnable(_)
            | Self::ScheduleDisable(_)
            | Self::ScheduleRemove(_)
            | Self::ServiceSet(_)
            | Self::ServiceAdd(_)
            | Self::ServiceStart(_)
            | Self::ServiceStop(_)
            | Self::ServiceRemove(_) => false,
            // Reload takes owner selection pins, so shutdown and context capture fence it.
            Self::TurnInterrupt(_) | Self::ShellBackground(_) | Self::AttachmentReload(_) => true,
            Self::ThreadImport(_)
            | Self::ThreadCreate(_)
            | Self::ThreadFork(_)
            | Self::ThreadDelete(_)
            | Self::ThreadDeleteSet(_)
            | Self::ThreadSet(_)
            | Self::MessageReply(_)
            | Self::MessageIgnore(_)
            | Self::MessageSend(_)
            | Self::MessageAsk(_)
            | Self::MessageCancel(_)
            | Self::RunRetry(_)
            | Self::RunStop(_)
            | Self::AttachmentAdd(_)
            | Self::AttachmentRemove(_)
            | Self::Compact(_)
            | Self::ContextEdit(_)
            | Self::ThreadRewind(_)
            | Self::ThreadArchive(_)
            | Self::ThreadTag(_)
            | Self::ThreadUnarchive(_) => true,
            Self::DraftImage(_) => false,
            Self::OwnerShutdown(_)
            | Self::Status(_)
            | Self::ModelList(_)
            | Self::ThreadList(_)
            | Self::ThreadActive(_)
            | Self::ThreadGet(_)
            | Self::ThreadBranches(_)
            | Self::ArtifactList(_)
            | Self::ArtifactGet(_)
            | Self::ServiceEndpoint(_)
            | Self::ContextList(_)
            | Self::ContextGet(_)
            | Self::ScheduleList(_)
            | Self::ServiceList(_)
            | Self::ServiceGet(_)
            | Self::ThreadTags(_)
            | Self::ThreadCwds(_)
            | Self::CompactList(_)
            | Self::CompactPreview(_)
            | Self::ShellList(_)
            | Self::UsageGet(_)
            | Self::ThreadDeletePreview(_)
            | Self::ThreadDeleteSetPreview(_)
            | Self::ThreadPrune(_)
            | Self::MessageGet(_)
            | Self::MessageList(_)
            | Self::MessageRecipients(_)
            | Self::MessagePending(_)
            | Self::IdResolve(_)
            | Self::OperationGet(_)
            | Self::OperationCancel(_)
            | Self::RunGet(_)
            | Self::RunList(_)
            | Self::TurnGet(_)
            | Self::TurnList(_)
            | Self::Wait(_)
            | Self::EventsWait(_)
            | Self::HistoryList(_)
            | Self::HistoryWindow(_)
            | Self::HistoryPendingCohort(_)
            | Self::OutputsWindow(_)
            | Self::ConversationObserve(_)
            | Self::HistoryRecall(_)
            | Self::HistoryReceived(_)
            | Self::FileRead(_)
            | Self::HistoryRead(_)
            | Self::HistorySearch(_)
            | Self::ThreadSize(_)
            | Self::HistoryExport(_)
            | Self::HistoryRelations(_)
            | Self::ShellGet(_)
            | Self::ShellRead(_)
            | Self::ShellWrite(_)
            | Self::ShellEof(_)
            | Self::ShellStop(_)
            | Self::AttachmentList(_)
            | Self::IndexStatus(_)
            | Self::IndexPreview(_)
            | Self::IndexBackfill(_)
            | Self::IndexRetry(_)
            | Self::IndexRebuild(_)
            | Self::IndexProbe(_)
            | Self::IndexShrink(_)
            | Self::IndexRemove(_)
            | Self::StorageStatus(_)
            | Self::StorageCollect(_)
            | Self::DocsSourceGet(_)
            | Self::DocsSourceList(_)
            | Self::ConfigGet(_)
            | Self::ConnectionTest(_)
            | Self::DocsSourceUpdate(_)
            | Self::DocsSourceAdd(_)
            | Self::DocsSourceRemove(_)
            | Self::ConfigSet(_)
            | Self::ConfigAdopt(_)
            | Self::CredentialsSet(_)
            | Self::CredentialsClear(_) => false,
        }
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::Validate;

    #[test]
    fn message_cancellation_is_atomic_database_work_with_receipts_and_shutdown_ordering() {
        let command = Command::MessageCancel(crate::protocol::MessageCancelArgs {
            message_ids: vec!["queued-message".into()],
        });
        assert_eq!(command.name(), "message.cancel");
        assert_eq!(command.route(), CommandRoute::Database);
        assert!(!command.is_read_only());
        assert!(command.requires_receipt());
        assert!(
            command.changes_context(),
            "cancellation must settle before shutdown captures the queue"
        );
        assert!(
            !command.runtime_cancellable(),
            "a DB transaction is not a cancellable model/runtime request"
        );
        assert!(
            !command.runtime_allowed_while_stopping(),
            "this flag only governs the runtime route"
        );
        command.validate().unwrap();
        let encoded = serde_json::to_value(&command).unwrap();
        let decoded: Command = serde_json::from_value(encoded).unwrap();
        assert_eq!(decoded.name(), "message.cancel");
        assert_eq!(decoded.route(), CommandRoute::Database);
        assert!(
            Command::MessageCancel(crate::protocol::MessageCancelArgs {
                message_ids: vec![]
            })
            .validate()
            .is_err()
        );
        assert!(
            Command::MessageCancel(crate::protocol::MessageCancelArgs {
                message_ids: vec!["same".into(), "same".into()]
            })
            .validate()
            .is_err()
        );
    }
}
