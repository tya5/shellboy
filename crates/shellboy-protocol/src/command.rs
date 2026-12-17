use crate::{
    command_args::*,
    execution::*,
    file_transfer::FileReadArgs,
    layer::{LayerArgs, LayerListArgs, LayerReadArgs},
    receipt::OperationTarget,
    service::*,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "command", content = "args")]
pub enum Command {
    #[serde(rename = "agent.turn.wait")]
    AgentTurnWait(crate::agent::WaitArgs),
    #[serde(rename = "agent.turn.append")]
    AgentTurnAppend(crate::agent::AppendArgs),
    #[serde(rename = "agent.turn.finish")]
    AgentTurnFinish(crate::agent::FinishArgs),
    #[serde(rename = "agent.turn.start")]
    AgentTurnStart(crate::agent::TurnStartArgs),
    #[serde(rename = "agent.background.report")]
    AgentBackgroundReport(crate::agent::BackgroundReportArgs),
    #[serde(rename = "agent.check.finish")]
    AgentCheckFinish(crate::agent::CheckFinishArgs),
    #[serde(rename = "agent.process.issue")]
    AgentProcessIssue(crate::agent::ProcessIssueArgs),
    #[serde(rename = "agent.process.retire")]
    AgentProcessRetire(crate::agent::ProcessRetireArgs),
    #[serde(rename = "draft.image")]
    DraftImage(DraftImageArgs),
    #[serde(rename = "owner.shutdown")]
    OwnerShutdown(OwnerShutdownArgs),
    #[serde(rename = "draft.save")]
    DraftSave(DraftSaveArgs),
    #[serde(rename = "draft.get")]
    DraftGet(DraftGetArgs),
    #[serde(rename = "draft.list")]
    DraftList(DraftListArgs),
    #[serde(rename = "draft.restore")]
    DraftRestore(DraftRestoreArgs),
    #[serde(rename = "draft.submit")]
    DraftSubmit(Box<DraftSubmitArgs>),
    #[serde(rename = "status")]
    Status(StatusArgs),
    #[serde(rename = "model.list")]
    ModelList(ModelListArgs),
    #[serde(rename = "thread.list")]
    ThreadList(ThreadListArgs),
    #[serde(rename = "thread.active")]
    ThreadActive(ThreadActiveArgs),
    #[serde(rename = "thread.get")]
    ThreadGet(ThreadGetArgs),
    #[serde(rename = "thread.size")]
    ThreadSize(ThreadSizeArgs),
    #[serde(rename = "layer.add")]
    LayerAdd(LayerArgs),
    #[serde(rename = "layer.list")]
    LayerList(LayerListArgs),
    #[serde(rename = "layer.get")]
    LayerGet(LayerArgs),
    #[serde(rename = "layer.read")]
    LayerRead(LayerReadArgs),
    #[serde(rename = "layer.update")]
    LayerUpdate(LayerArgs),
    #[serde(rename = "layer.remove")]
    LayerRemove(LayerArgs),
    #[serde(rename = "thread.branches")]
    ThreadBranches(ThreadBranchesArgs),
    #[serde(rename = "usage.get")]
    UsageGet(UsageGetArgs),
    #[serde(rename = "compact.list")]
    CompactList(CompactListArgs),
    #[serde(rename = "shell.list")]
    ShellList(ShellListArgs),
    #[serde(rename = "thread.create")]
    ThreadCreate(ThreadCreateArgs),
    #[serde(rename = "thread.import")]
    ThreadImport(ThreadImportArgs),
    #[serde(rename = "thread.fork")]
    ThreadFork(ThreadForkArgs),
    #[serde(rename = "thread.delete")]
    ThreadDelete(ThreadDeleteArgs),
    #[serde(rename = "thread.delete_preview")]
    ThreadDeletePreview(ThreadDeleteArgs),
    #[serde(rename = "thread.delete_set_preview")]
    ThreadDeleteSetPreview(ThreadDeleteSetArgs),
    #[serde(rename = "thread.delete_set")]
    ThreadDeleteSet(ThreadDeleteSetCommitArgs),
    #[serde(rename = "thread.prune")]
    ThreadPrune(ThreadPruneArgs),
    #[serde(rename = "thread.rewind")]
    ThreadRewind(ThreadRewindArgs),
    #[serde(rename = "thread.archive")]
    ThreadArchive(ThreadArchiveArgs),
    #[serde(rename = "thread.unarchive")]
    ThreadUnarchive(ThreadArchiveArgs),
    #[serde(rename = "thread.tag")]
    ThreadTag(ThreadTagArgs),
    #[serde(rename = "artifact.add")]
    ArtifactAdd(ArtifactAddArgs),
    #[serde(rename = "artifact.update")]
    ArtifactUpdate(ArtifactUpdateArgs),
    #[serde(rename = "artifact.list")]
    ArtifactList(ArtifactListArgs),
    #[serde(rename = "artifact.get")]
    ArtifactGet(ArtifactGetArgs),
    #[serde(rename = "artifact.remove")]
    ArtifactRemove(ArtifactRemoveArgs),
    #[serde(rename = "service.add")]
    ServiceAdd(ServiceAddArgs),
    #[serde(rename = "service.list")]
    ServiceList(ThreadTarget),
    #[serde(rename = "service.get")]
    ServiceGet(ServiceTarget),
    #[serde(rename = "service.set")]
    ServiceSet(ServiceSetArgs),
    #[serde(rename = "service.endpoint")]
    ServiceEndpoint(ServiceEndpointArgs),
    #[serde(rename = "service.start")]
    ServiceStart(ServiceTarget),
    #[serde(rename = "service.stop")]
    ServiceStop(ServiceTarget),
    #[serde(rename = "service.remove")]
    ServiceRemove(ServiceTarget),
    #[serde(rename = "context.add")]
    ContextAdd(ContextAddArgs),
    #[serde(rename = "context.list")]
    ContextList(ContextListArgs),
    #[serde(rename = "context.get")]
    ContextGet(ContextTarget),
    #[serde(rename = "context.set")]
    ContextSet(ContextSetArgs),
    #[serde(rename = "context.remove")]
    ContextRemove(ContextTarget),
    #[serde(rename = "schedule.add")]
    ScheduleAdd(ScheduleAddArgs),
    #[serde(rename = "schedule.list")]
    ScheduleList(ThreadTarget),
    #[serde(rename = "schedule.set")]
    ScheduleSet(ScheduleSetArgs),
    #[serde(rename = "schedule.enable")]
    ScheduleEnable(ScheduleTarget),
    #[serde(rename = "schedule.disable")]
    ScheduleDisable(ScheduleTarget),
    #[serde(rename = "schedule.remove")]
    ScheduleRemove(ScheduleTarget),

    #[serde(rename = "thread.tags")]
    ThreadTags(ThreadTagsArgs),
    #[serde(rename = "thread.cwds")]
    ThreadCwds(ThreadCwdsArgs),
    #[serde(rename = "thread.set")]
    ThreadSet(Box<ThreadSetArgs>),
    #[serde(rename = "id.resolve")]
    IdResolve(IdResolveArgs),
    #[serde(rename = "message.reply")]
    MessageReply(MessageReplyArgs),
    #[serde(rename = "message.ignore")]
    MessageIgnore(MessageIgnoreArgs),
    #[serde(rename = "message.ask")]
    MessageAsk(MessageAskArgs),
    #[serde(rename = "message.send")]
    MessageSend(MessageSendArgs),
    #[serde(rename = "message.get")]
    MessageGet(MessageTarget),
    #[serde(rename = "message.list")]
    MessageList(MessageListArgs),
    #[serde(rename = "message.recipients")]
    MessageRecipients(MessageRecipientsArgs),
    #[serde(rename = "message.pending")]
    MessagePending(MessagePendingArgs),
    #[serde(rename = "message.cancel")]
    MessageCancel(MessageCancelArgs),
    #[serde(rename = "operation.get")]
    OperationGet(OperationTarget),
    #[serde(rename = "operation.cancel")]
    OperationCancel(OperationTarget),
    #[serde(rename = "run.get")]
    RunGet(RunTarget),
    #[serde(rename = "run.list")]
    RunList(RunListArgs),
    #[serde(rename = "run.retry")]
    RunRetry(RunRetryArgs),
    #[serde(rename = "run.stop")]
    RunStop(RunStopTarget),
    #[serde(rename = "turn.get")]
    TurnGet(TurnTarget),
    #[serde(rename = "turn.list")]
    TurnList(TurnListArgs),
    #[serde(rename = "turn.interrupt")]
    TurnInterrupt(TurnTarget),
    #[serde(rename = "wait")]
    Wait(WaitArgs),
    #[serde(rename = "events.wait")]
    EventsWait(EventsWaitArgs),
    #[serde(rename = "outputs.window")]
    OutputsWindow(OutputsWindowArgs),
    #[serde(rename = "history.list")]
    HistoryList(HistoryListArgs),
    #[serde(rename = "history.window")]
    HistoryWindow(HistoryWindowArgs),
    #[serde(rename = "history.pending_cohort")]
    HistoryPendingCohort(HistoryPendingCohortArgs),
    #[serde(rename = "conversation.observe")]
    ConversationObserve(ConversationObserveArgs),
    #[serde(rename = "history.recall")]
    HistoryRecall(HistoryRecallArgs),
    #[serde(rename = "history.received")]
    HistoryReceived(HistoryReceivedArgs),
    #[serde(rename = "file.read")]
    FileRead(FileReadArgs),
    #[serde(rename = "history.read")]
    HistoryRead(HistoryReadArgs),
    #[serde(rename = "history.search")]
    HistorySearch(HistorySearchArgs),
    #[serde(rename = "history.export")]
    HistoryExport(HistoryExportArgs),
    #[serde(rename = "history.relations")]
    HistoryRelations(HistoryRelationsArgs),
    #[serde(rename = "shell.get")]
    ShellGet(ExecutionTarget),
    #[serde(rename = "shell.read")]
    ShellRead(ShellReadArgs),
    #[serde(rename = "shell.write")]
    ShellWrite(ShellWriteArgs),
    #[serde(rename = "shell.eof")]
    ShellEof(ExecutionTarget),
    #[serde(rename = "shell.background")]
    ShellBackground(ExecutionTarget),
    #[serde(rename = "shell.stop")]
    ShellStop(ExecutionTarget),
    #[serde(rename = "attachment.add")]
    AttachmentAdd(AttachmentAddArgs),
    #[serde(rename = "attachment.list")]
    AttachmentList(AttachmentListArgs),
    #[serde(rename = "attachment.reload")]
    AttachmentReload(AttachmentReloadArgs),
    #[serde(rename = "attachment.remove")]
    AttachmentRemove(AttachmentRemoveArgs),
    #[serde(rename = "compact.preview")]
    CompactPreview(Box<CompactPreviewArgs>),
    #[serde(rename = "compact")]
    Compact(ThreadTarget),
    #[serde(rename = "context.edit")]
    ContextEdit(ContextEditArgs),
    #[serde(rename = "index.status")]
    IndexStatus(IndexStatusArgs),
    #[serde(rename = "index.preview")]
    IndexPreview(IndexArgs),
    #[serde(rename = "index.backfill")]
    IndexBackfill(IndexArgs),
    #[serde(rename = "index.retry")]
    IndexRetry(IndexArgs),
    #[serde(rename = "index.rebuild")]
    IndexRebuild(IndexArgs),
    #[serde(rename = "index.probe")]
    IndexProbe(IndexProbeArgs),
    #[serde(rename = "index.shrink")]
    IndexShrink(IndexShrinkArgs),
    #[serde(rename = "index.remove")]
    IndexRemove(IndexRemoveArgs),
    #[serde(rename = "storage.status")]
    StorageStatus(StorageArgs),
    #[serde(rename = "storage.collect")]
    StorageCollect(StorageArgs),
    #[serde(rename = "config.get")]
    ConfigGet(ConfigGetArgs),
    #[serde(rename = "config.set")]
    ConfigSet(ConfigSetArgs),
    #[serde(rename = "config.adopt")]
    ConfigAdopt(ConfigAdoptArgs),
    #[serde(rename = "docs.source.list")]
    DocsSourceList(DocsSourceListArgs),
    #[serde(rename = "docs.source.get")]
    DocsSourceGet(DocsSourceGetArgs),
    #[serde(rename = "docs.source.add")]
    DocsSourceAdd(DocsSourceAddArgs),
    #[serde(rename = "docs.source.update")]
    DocsSourceUpdate(DocsSourceUpdateArgs),
    #[serde(rename = "docs.source.remove")]
    DocsSourceRemove(DocsSourceRemoveArgs),
    #[serde(rename = "credentials.set")]
    CredentialsSet(CredentialsSetArgs),
    #[serde(rename = "credentials.clear")]
    CredentialsClear(CredentialsClearArgs),
    #[serde(rename = "connection.test")]
    ConnectionTest(ConnectionTestArgs),
}

impl Command {
    /// Canonical protocol name, independent from translated UI titles.
    pub fn name(&self) -> &'static str {
        match self {
            Self::DraftImage(_) => "draft.image",
            Self::OwnerShutdown(_) => "owner.shutdown",
            Self::DraftSave(_) => "draft.save",
            Self::DraftGet(_) => "draft.get",
            Self::DraftList(_) => "draft.list",
            Self::DraftRestore(_) => "draft.restore",
            Self::DraftSubmit(_) => "draft.submit",
            Self::Status(_) => "status",
            Self::ModelList(_) => "model.list",
            Self::AgentTurnWait(_) => "agent.turn.wait",
            Self::AgentCheckFinish(_) => "agent.check.finish",
            Self::AgentProcessIssue(_) => "agent.process.issue",
            Self::AgentProcessRetire(_) => "agent.process.retire",
            Self::AgentTurnAppend(_) => "agent.turn.append",
            Self::AgentTurnFinish(_) => "agent.turn.finish",
            Self::AgentTurnStart(_) => "agent.turn.start",
            Self::AgentBackgroundReport(_) => "agent.background.report",
            Self::ThreadList(_) => "thread.list",
            Self::ThreadActive(_) => "thread.active",
            Self::ThreadGet(_) => "thread.get",
            Self::ThreadSize(_) => "thread.size",
            Self::LayerAdd(_) => "layer.add",
            Self::LayerList(_) => "layer.list",
            Self::LayerGet(_) => "layer.get",
            Self::LayerRead(_) => "layer.read",
            Self::LayerUpdate(_) => "layer.update",
            Self::LayerRemove(_) => "layer.remove",
            Self::ThreadBranches(_) => "thread.branches",
            Self::UsageGet(_) => "usage.get",
            Self::CompactList(_) => "compact.list",
            Self::ShellList(_) => "shell.list",
            Self::ThreadCreate(_) => "thread.create",
            Self::ThreadImport(_) => "thread.import",
            Self::ThreadFork(_) => "thread.fork",
            Self::ThreadDelete(_) => "thread.delete",
            Self::ThreadDeletePreview(_) => "thread.delete_preview",
            Self::ThreadDeleteSetPreview(_) => "thread.delete_set_preview",
            Self::ThreadDeleteSet(_) => "thread.delete_set",
            Self::ThreadPrune(_) => "thread.prune",
            Self::ThreadRewind(_) => "thread.rewind",
            Self::ThreadArchive(_) => "thread.archive",
            Self::ThreadUnarchive(_) => "thread.unarchive",
            Self::ThreadTag(_) => "thread.tag",
            Self::ArtifactAdd(_) => "artifact.add",
            Self::ArtifactUpdate(_) => "artifact.update",
            Self::ArtifactList(_) => "artifact.list",
            Self::ArtifactGet(_) => "artifact.get",
            Self::ArtifactRemove(_) => "artifact.remove",
            Self::ServiceAdd(_) => "service.add",
            Self::ServiceList(_) => "service.list",
            Self::ServiceGet(_) => "service.get",
            Self::ServiceSet(_) => "service.set",
            Self::ServiceEndpoint(_) => "service.endpoint",
            Self::ServiceStart(_) => "service.start",
            Self::ServiceStop(_) => "service.stop",
            Self::ServiceRemove(_) => "service.remove",
            Self::ContextAdd(_) => "context.add",
            Self::ContextList(_) => "context.list",
            Self::ContextGet(_) => "context.get",
            Self::ContextSet(_) => "context.set",
            Self::ContextRemove(_) => "context.remove",
            Self::ScheduleAdd(_) => "schedule.add",
            Self::ScheduleList(_) => "schedule.list",
            Self::ScheduleSet(_) => "schedule.set",
            Self::ScheduleEnable(_) => "schedule.enable",
            Self::ScheduleDisable(_) => "schedule.disable",
            Self::ScheduleRemove(_) => "schedule.remove",
            Self::ThreadTags(_) => "thread.tags",
            Self::ThreadCwds(_) => "thread.cwds",
            Self::ThreadSet(_) => "thread.set",
            Self::IdResolve(_) => "id.resolve",
            Self::MessageReply(_) => "message.reply",
            Self::MessageIgnore(_) => "message.ignore",
            Self::MessageAsk(_) => "message.ask",
            Self::MessageSend(_) => "message.send",
            Self::MessageGet(_) => "message.get",
            Self::MessageList(_) => "message.list",
            Self::MessageRecipients(_) => "message.recipients",
            Self::MessagePending(_) => "message.pending",
            Self::MessageCancel(_) => "message.cancel",
            Self::OperationGet(_) => "operation.get",
            Self::OperationCancel(_) => "operation.cancel",
            Self::RunGet(_) => "run.get",
            Self::RunList(_) => "run.list",
            Self::RunRetry(_) => "run.retry",
            Self::RunStop(_) => "run.stop",
            Self::TurnGet(_) => "turn.get",
            Self::TurnList(_) => "turn.list",
            Self::TurnInterrupt(_) => "turn.interrupt",
            Self::Wait(_) => "wait",
            Self::EventsWait(_) => "events.wait",
            Self::OutputsWindow(_) => "outputs.window",
            Self::HistoryList(_) => "history.list",
            Self::HistoryWindow(_) => "history.window",
            Self::HistoryPendingCohort(_) => "history.pending_cohort",
            Self::ConversationObserve(_) => "conversation.observe",
            Self::HistoryRecall(_) => "history.recall",
            Self::HistoryReceived(_) => "history.received",
            Self::FileRead(_) => "file.read",
            Self::HistoryRead(_) => "history.read",
            Self::HistorySearch(_) => "history.search",
            Self::HistoryExport(_) => "history.export",
            Self::HistoryRelations(_) => "history.relations",
            Self::ShellGet(_) => "shell.get",
            Self::ShellRead(_) => "shell.read",
            Self::ShellWrite(_) => "shell.write",
            Self::ShellEof(_) => "shell.eof",
            Self::ShellBackground(_) => "shell.background",
            Self::ShellStop(_) => "shell.stop",
            Self::AttachmentAdd(_) => "attachment.add",
            Self::AttachmentList(_) => "attachment.list",
            Self::AttachmentReload(_) => "attachment.reload",
            Self::AttachmentRemove(_) => "attachment.remove",
            Self::CompactPreview(_) => "compact.preview",
            Self::Compact(_) => "compact",
            Self::ContextEdit(_) => "context.edit",
            Self::IndexStatus(_) => "index.status",
            Self::IndexPreview(_) => "index.preview",
            Self::IndexBackfill(_) => "index.backfill",
            Self::IndexRetry(_) => "index.retry",
            Self::IndexRebuild(_) => "index.rebuild",
            Self::IndexProbe(_) => "index.probe",
            Self::IndexShrink(_) => "index.shrink",
            Self::IndexRemove(_) => "index.remove",
            Self::StorageStatus(_) => "storage.status",
            Self::StorageCollect(_) => "storage.collect",
            Self::ConfigGet(_) => "config.get",
            Self::ConfigSet(_) => "config.set",
            Self::ConfigAdopt(_) => "config.adopt",
            Self::DocsSourceGet(_) => "docs.source.get",
            Self::DocsSourceList(_) => "docs.source.list",
            Self::DocsSourceUpdate(_) => "docs.source.update",
            Self::DocsSourceAdd(_) => "docs.source.add",
            Self::DocsSourceRemove(_) => "docs.source.remove",
            Self::CredentialsSet(_) => "credentials.set",
            Self::CredentialsClear(_) => "credentials.clear",
            Self::ConnectionTest(_) => "connection.test",
        }
    }
    /// Observes targets without changing their state; receipt metadata and API cost are separate.
    pub fn is_read_only(&self) -> bool {
        match self {
            Self::LayerList(_) | Self::LayerGet(_) | Self::LayerRead(_) => true,
            Self::LayerAdd(_) | Self::LayerUpdate(_) | Self::LayerRemove(_) => false,
            Self::OperationCancel(_)
            | Self::AgentTurnWait(_)
            | Self::AgentCheckFinish(_)
            | Self::AgentProcessIssue(_)
            | Self::AgentProcessRetire(_)
            | Self::AgentTurnAppend(_)
            | Self::AgentTurnStart(_)
            | Self::AgentBackgroundReport(_)
            | Self::AgentTurnFinish(_) => false,
            Self::ThreadPrune(args) => args.dry_run,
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
            | Self::ThreadActive(_)
            | Self::ThreadGet(_)
            | Self::ThreadSize(_)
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
            | Self::OutputsWindow(_)
            | Self::HistoryPendingCohort(_)
            | Self::HistoryWindow(_)
            | Self::ConversationObserve(_)
            | Self::HistoryRecall(_)
            | Self::HistoryReceived(_)
            | Self::FileRead(_)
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
            | Self::DocsSourceGet(_)
            | Self::DocsSourceList(_)
            | Self::ConfigGet(_) => true,
            Self::DraftImage(args) => matches!(args.action, DraftImageAction::Limits),
            Self::OwnerShutdown(_)
            | Self::ThreadImport(_)
            | Self::ThreadCreate(_)
            | Self::ThreadFork(_)
            | Self::ThreadDelete(_)
            | Self::ThreadDeleteSet(_)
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
