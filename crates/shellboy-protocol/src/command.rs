use super::*;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "command", content = "args")]
pub enum Command {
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
    #[serde(rename = "thread.get")]
    ThreadGet(ThreadGetArgs),
    #[serde(rename = "layer.add")]
    LayerAdd(LayerArgs),
    #[serde(rename = "layer.list")]
    LayerList(LayerListArgs),
    #[serde(rename = "layer.get")]
    LayerGet(LayerArgs),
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
    #[serde(rename = "artifact.read")]
    ArtifactRead(ArtifactReadArgs),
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
    #[serde(rename = "history.list")]
    HistoryList(HistoryListArgs),
    #[serde(rename = "history.window")]
    HistoryWindow(HistoryWindowArgs),
    #[serde(rename = "history.recall")]
    HistoryRecall(HistoryRecallArgs),
    #[serde(rename = "history.received")]
    HistoryReceived(HistoryReceivedArgs),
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
    #[serde(rename = "docs.source.add")]
    DocsSourceAdd(DocsSourceAddArgs),
    #[serde(rename = "docs.source.remove")]
    DocsSourceRemove(DocsSourceRemoveArgs),
    #[serde(rename = "credentials.set")]
    CredentialsSet(CredentialsSetArgs),
    #[serde(rename = "credentials.clear")]
    CredentialsClear(CredentialsClearArgs),
    #[serde(rename = "connection.test")]
    ConnectionTest(ConnectionTestArgs),
}
