//! Command names and independent lifecycle classifications; no dispatch engine.
use super::Command;

/// Dispatch ownership only; independent from mutation and receipt semantics.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CommandRoute {
    Database,
    Runtime,
    StatusProjection,
}
impl Command {
    fn name_and_route(&self) -> (&'static str, CommandRoute) {
        match self {
            Self::DraftImage(_) => ("draft.image", CommandRoute::Database),
            Self::DraftSubmit(_) => ("draft.submit", CommandRoute::Database),
            Self::DraftRestore(_) => ("draft.restore", CommandRoute::Database),
            Self::DraftGet(_) => ("draft.get", CommandRoute::Database),
            Self::DraftList(_) => ("draft.list", CommandRoute::Database),
            Self::DraftSave(_) => ("draft.save", CommandRoute::Database),
            Self::OwnerShutdown(_) => ("owner.shutdown", CommandRoute::Database),
            Self::Status(a) => (
                "status",
                if a.memory {
                    CommandRoute::Runtime
                } else {
                    CommandRoute::StatusProjection
                },
            ),
            Self::ModelList(_) => ("model.list", CommandRoute::Runtime),
            Self::ThreadList(_) => ("thread.list", CommandRoute::Database),
            Self::ThreadGet(_) => ("thread.get", CommandRoute::Database),
            Self::LayerAdd(_) => ("layer.add", CommandRoute::Runtime),
            Self::LayerList(_) => ("layer.list", CommandRoute::Runtime),
            Self::LayerGet(_) => ("layer.get", CommandRoute::Runtime),
            Self::LayerUpdate(_) => ("layer.update", CommandRoute::Runtime),
            Self::LayerRemove(_) => ("layer.remove", CommandRoute::Runtime),
            Self::ThreadBranches(_) => ("thread.branches", CommandRoute::Database),
            Self::UsageGet(_) => ("usage.get", CommandRoute::Database),
            Self::CompactList(_) => ("compact.list", CommandRoute::Database),
            Self::CompactPreview(_) => ("compact.preview", CommandRoute::Database),
            Self::ShellList(_) => ("shell.list", CommandRoute::Database),
            Self::ThreadImport(_) => ("thread.import", CommandRoute::Database),
            Self::ThreadCreate(_) => ("thread.create", CommandRoute::Database),
            Self::ThreadFork(_) => ("thread.fork", CommandRoute::Database),
            Self::ThreadDelete(_) => ("thread.delete", CommandRoute::Runtime),
            Self::ThreadDeleteSet(_) => ("thread.delete_set", CommandRoute::Runtime),
            Self::ThreadDeletePreview(_) => ("thread.delete_preview", CommandRoute::Database),
            Self::ThreadDeleteSetPreview(_) => {
                ("thread.delete_set_preview", CommandRoute::Database)
            }
            Self::ThreadPrune(_) => ("thread.prune", CommandRoute::Database),
            Self::ThreadRewind(_) => ("thread.rewind", CommandRoute::Database),
            Self::ThreadArchive(_) => ("thread.archive", CommandRoute::Database),
            Self::ThreadUnarchive(_) => ("thread.unarchive", CommandRoute::Database),
            Self::ThreadTag(_) => ("thread.tag", CommandRoute::Database),
            Self::ArtifactAdd(_) => ("artifact.add", CommandRoute::Database),
            Self::ArtifactUpdate(_) => ("artifact.update", CommandRoute::Database),
            Self::ArtifactList(_) => ("artifact.list", CommandRoute::Database),
            Self::ArtifactGet(_) => ("artifact.get", CommandRoute::Database),
            Self::ArtifactRemove(_) => ("artifact.remove", CommandRoute::Database),
            // Database lookup, then a bounded blocking file read; see artifacts::content.
            Self::ArtifactRead(_) => ("artifact.read", CommandRoute::Runtime),
            Self::ServiceAdd(_) => ("service.add", CommandRoute::Database),
            Self::ServiceList(_) => ("service.list", CommandRoute::Database),
            Self::ServiceGet(_) => ("service.get", CommandRoute::Database),
            Self::ServiceSet(_) => ("service.set", CommandRoute::Database),
            Self::ServiceEndpoint(_) => ("service.endpoint", CommandRoute::Runtime),
            Self::ServiceStart(_) => ("service.start", CommandRoute::Database),
            Self::ServiceStop(_) => ("service.stop", CommandRoute::Runtime),
            Self::ServiceRemove(_) => ("service.remove", CommandRoute::Runtime),
            Self::ContextAdd(_) => ("context.add", CommandRoute::Database),
            Self::ContextList(_) => ("context.list", CommandRoute::Database),
            Self::ContextGet(_) => ("context.get", CommandRoute::Database),
            Self::ContextSet(_) => ("context.set", CommandRoute::Database),
            Self::ContextRemove(_) => ("context.remove", CommandRoute::Database),
            Self::ScheduleAdd(_) => ("schedule.add", CommandRoute::Database),
            Self::ScheduleSet(_) => ("schedule.set", CommandRoute::Database),
            Self::ScheduleEnable(_) => ("schedule.enable", CommandRoute::Database),
            Self::ScheduleDisable(_) => ("schedule.disable", CommandRoute::Database),
            Self::ScheduleRemove(_) => ("schedule.remove", CommandRoute::Runtime),
            Self::ScheduleList(_) => ("schedule.list", CommandRoute::Database),
            Self::ThreadTags(_) => ("thread.tags", CommandRoute::Database),
            Self::ThreadCwds(_) => ("thread.cwds", CommandRoute::Database),
            Self::ThreadSet(_) => ("thread.set", CommandRoute::Database),
            Self::MessageReply(_) => ("message.reply", CommandRoute::Database),
            Self::MessageSend(_) => ("message.send", CommandRoute::Database),
            Self::MessageAsk(_) => ("message.ask", CommandRoute::Database),
            Self::MessageCancel(_) => ("message.cancel", CommandRoute::Database),
            Self::MessageGet(_) => ("message.get", CommandRoute::Database),
            Self::MessageList(_) => ("message.list", CommandRoute::Database),
            Self::MessagePending(_) => ("message.pending", CommandRoute::Database),
            Self::MessageRecipients(_) => ("message.recipients", CommandRoute::Database),
            Self::IdResolve(_) => ("id.resolve", CommandRoute::Database),
            Self::OperationGet(_) => ("operation.get", CommandRoute::Database),
            Self::OperationCancel(_) => ("operation.cancel", CommandRoute::Runtime),
            Self::RunGet(_) => ("run.get", CommandRoute::Database),
            Self::RunList(_) => ("run.list", CommandRoute::Database),
            Self::RunRetry(_) => ("run.retry", CommandRoute::Database),
            Self::RunStop(_) => ("run.stop", CommandRoute::Database),
            Self::TurnInterrupt(_) => ("turn.interrupt", CommandRoute::Runtime),
            Self::ShellBackground(_) => ("shell.background", CommandRoute::Runtime),
            Self::TurnGet(_) => ("turn.get", CommandRoute::Database),
            Self::TurnList(_) => ("turn.list", CommandRoute::Database),
            Self::Wait(_) => ("wait", CommandRoute::Runtime),
            Self::EventsWait(_) => ("events.wait", CommandRoute::Runtime),
            Self::HistoryList(_) => ("history.list", CommandRoute::Database),
            Self::HistoryWindow(_) => ("history.window", CommandRoute::Database),
            Self::HistoryRecall(_) => ("history.recall", CommandRoute::Database),
            Self::HistoryReceived(_) => ("history.received", CommandRoute::Database),
            Self::HistoryRead(_) => ("history.read", CommandRoute::Database),
            Self::HistorySearch(_) => ("history.search", CommandRoute::Runtime),
            Self::HistoryExport(_) => ("history.export", CommandRoute::Database),
            Self::HistoryRelations(_) => ("history.relations", CommandRoute::Database),
            Self::ShellGet(_) => ("shell.get", CommandRoute::Runtime),
            Self::ShellRead(_) => ("shell.read", CommandRoute::Runtime),
            Self::ShellWrite(_) => ("shell.write", CommandRoute::Runtime),
            Self::ShellEof(_) => ("shell.eof", CommandRoute::Runtime),
            Self::ShellStop(_) => ("shell.stop", CommandRoute::Runtime),
            Self::AttachmentAdd(_) => ("attachment.add", CommandRoute::Database),
            Self::AttachmentList(_) => ("attachment.list", CommandRoute::Database),
            Self::AttachmentReload(_) => ("attachment.reload", CommandRoute::Runtime),
            Self::AttachmentRemove(_) => ("attachment.remove", CommandRoute::Database),
            Self::Compact(_) => ("compact", CommandRoute::Database),
            Self::ContextEdit(_) => ("context.edit", CommandRoute::Database),
            Self::IndexStatus(_) => ("index.status", CommandRoute::Runtime),
            Self::IndexPreview(_) => ("index.preview", CommandRoute::Runtime),
            Self::IndexBackfill(_) => ("index.backfill", CommandRoute::Runtime),
            Self::IndexRetry(_) => ("index.retry", CommandRoute::Runtime),
            Self::IndexRebuild(_) => ("index.rebuild", CommandRoute::Runtime),
            Self::IndexProbe(_) => ("index.probe", CommandRoute::Runtime),
            Self::IndexShrink(_) => ("index.shrink", CommandRoute::Runtime),
            Self::IndexRemove(_) => ("index.remove", CommandRoute::Runtime),
            Self::StorageStatus(_) => ("storage.status", CommandRoute::Runtime),
            Self::StorageCollect(_) => ("storage.collect", CommandRoute::Runtime),
            Self::ConfigGet(_) => ("config.get", CommandRoute::Runtime),
            Self::ConfigSet(_) => ("config.set", CommandRoute::Runtime),
            Self::ConfigAdopt(_) => ("config.adopt", CommandRoute::Runtime),
            Self::DocsSourceList(_) => ("docs.source.list", CommandRoute::Runtime),
            Self::DocsSourceAdd(_) => ("docs.source.add", CommandRoute::Runtime),
            Self::DocsSourceRemove(_) => ("docs.source.remove", CommandRoute::Runtime),
            Self::CredentialsSet(_) => ("credentials.set", CommandRoute::Runtime),
            Self::CredentialsClear(_) => ("credentials.clear", CommandRoute::Runtime),
            Self::ConnectionTest(_) => ("connection.test", CommandRoute::Runtime),
        }
    }
    /// Canonical protocol name, independent from translated UI titles.
    pub fn name(&self) -> &'static str {
        self.name_and_route().0
    }
    pub(crate) fn route(&self) -> CommandRoute {
        self.name_and_route().1
    }
    /// Observations are evaluated afresh and never consume durable receipts.
    /// Wait remains stateful: it owns registration and changes caller activity.
    pub(crate) fn requires_receipt(&self) -> bool {
        match self {
            Self::OperationCancel(_) => false,
            Self::DraftImage(args) => matches!(args.action, super::DraftImageAction::Commit { .. }),
            _ => !self.is_read_only(),
        }
    }
    /// May owner shutdown drop the runtime action before receipt finalization?
    pub(crate) fn runtime_cancellable(&self) -> bool {
        match self {
            Self::LayerList(_) | Self::LayerGet(_) => true,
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
            | Self::ArtifactRead(_)
            | Self::ServiceEndpoint(_)
            | Self::IndexPreview(_)
            | Self::HistorySearch(_)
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
            | Self::DocsSourceList(_)
            | Self::ConfigGet(_) => true,
            Self::TurnInterrupt(_) | Self::ShellBackground(_) => false,
            Self::DraftImage(_) => false,
            Self::OwnerShutdown(_)
            | Self::ThreadList(_)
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
            | Self::DocsSourceAdd(_)
            | Self::DocsSourceRemove(_)
            | Self::ConfigSet(_)
            | Self::ConfigAdopt(_)
            | Self::CredentialsSet(_)
            | Self::CredentialsClear(_) => false,
        }
    }
    /// Late runtime cleanup allowed after cancellation; not the IPC reserved lane.
    pub(crate) fn runtime_allowed_while_stopping(&self) -> bool {
        match self {
            Self::LayerList(_) | Self::LayerGet(_) => true,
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
            | Self::ThreadGet(_)
            | Self::ThreadBranches(_)
            | Self::ArtifactList(_)
            | Self::ArtifactGet(_)
            | Self::ArtifactRead(_)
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
            | Self::HistoryRecall(_)
            | Self::HistoryReceived(_)
            | Self::HistoryRead(_)
            | Self::HistorySearch(_)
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
            | Self::DocsSourceList(_)
            | Self::ConfigGet(_)
            | Self::ConnectionTest(_)
            | Self::DocsSourceAdd(_)
            | Self::DocsSourceRemove(_)
            | Self::ConfigSet(_)
            | Self::ConfigAdopt(_)
            | Self::CredentialsSet(_)
            | Self::CredentialsClear(_) => false,
        }
    }
    /// Must finish admission before the graceful-shutdown context capture?
    pub(crate) fn changes_context(&self) -> bool {
        match self {
            Self::LayerList(_) | Self::LayerGet(_) => false,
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
            | Self::ThreadGet(_)
            | Self::ThreadBranches(_)
            | Self::ArtifactList(_)
            | Self::ArtifactGet(_)
            | Self::ArtifactRead(_)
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
            | Self::HistoryRecall(_)
            | Self::HistoryReceived(_)
            | Self::HistoryRead(_)
            | Self::HistorySearch(_)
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
            | Self::DocsSourceList(_)
            | Self::ConfigGet(_)
            | Self::ConnectionTest(_)
            | Self::DocsSourceAdd(_)
            | Self::DocsSourceRemove(_)
            | Self::ConfigSet(_)
            | Self::ConfigAdopt(_)
            | Self::CredentialsSet(_)
            | Self::CredentialsClear(_) => false,
        }
    }
    /// Observes targets without changing their state; receipt metadata and API cost are separate.
    pub fn is_read_only(&self) -> bool {
        match self {
            Self::LayerList(_) | Self::LayerGet(_) => true,
            Self::LayerAdd(_) | Self::LayerUpdate(_) | Self::LayerRemove(_) => false,
            Self::OperationCancel(_) => false,
            Self::TurnInterrupt(_) | Self::ShellBackground(_) => false,
            Self::DraftGet(_) | Self::DraftList(_) | Self::DraftRestore(_) => true,
            Self::DraftSave(_) | Self::DraftSubmit(_) => false,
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
            Self::Status(_)
            | Self::ModelList(_)
            | Self::ThreadList(_)
            | Self::ThreadGet(_)
            | Self::ThreadBranches(_)
            | Self::ArtifactList(_)
            | Self::ArtifactGet(_)
            | Self::ArtifactRead(_)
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
            | Self::MessageGet(_)
            | Self::MessageList(_)
            | Self::MessageRecipients(_)
            | Self::MessagePending(_)
            | Self::IdResolve(_)
            | Self::OperationGet(_)
            | Self::RunGet(_)
            | Self::RunList(_)
            | Self::TurnGet(_)
            | Self::TurnList(_)
            | Self::HistoryList(_)
            | Self::HistoryWindow(_)
            | Self::HistoryRecall(_)
            | Self::HistoryReceived(_)
            | Self::HistoryRead(_)
            | Self::HistorySearch(_)
            | Self::HistoryExport(_)
            | Self::HistoryRelations(_)
            | Self::ShellGet(_)
            | Self::ShellRead(_)
            | Self::AttachmentReload(_)
            | Self::AttachmentList(_)
            | Self::EventsWait(_)
            | Self::IndexStatus(_)
            | Self::IndexPreview(_)
            | Self::StorageStatus(_)
            | Self::ConnectionTest(_)
            | Self::DocsSourceList(_)
            | Self::ConfigGet(_) => true,
            Self::DraftImage(_) => false,
            Self::OwnerShutdown(_)
            | Self::ThreadImport(_)
            | Self::ThreadCreate(_)
            | Self::ThreadFork(_)
            | Self::ThreadDelete(_)
            | Self::ThreadDeleteSet(_)
            | Self::ThreadPrune(_)
            | Self::ThreadRewind(_)
            | Self::ThreadArchive(_)
            | Self::ThreadTag(_)
            | Self::ThreadUnarchive(_)
            | Self::ThreadSet(_)
            | Self::MessageReply(_)
            | Self::MessageSend(_)
            | Self::MessageAsk(_)
            | Self::MessageCancel(_)
            | Self::RunRetry(_)
            | Self::RunStop(_)
            | Self::Wait(_)
            | Self::ShellWrite(_)
            | Self::ShellEof(_)
            | Self::ShellStop(_)
            | Self::AttachmentAdd(_)
            | Self::AttachmentRemove(_)
            | Self::Compact(_)
            | Self::ContextEdit(_)
            | Self::IndexBackfill(_)
            | Self::IndexRetry(_)
            | Self::IndexRebuild(_)
            | Self::IndexProbe(_)
            | Self::IndexShrink(_)
            | Self::IndexRemove(_)
            | Self::StorageCollect(_)
            | Self::DocsSourceAdd(_)
            | Self::DocsSourceRemove(_)
            | Self::ConfigSet(_)
            | Self::ConfigAdopt(_)
            | Self::CredentialsSet(_)
            | Self::CredentialsClear(_) => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
