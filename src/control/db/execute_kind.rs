//! Fixed command labels for DB jobs without capturing request data in diagnostics.
use crate::{
    protocol::Command,
    storage::{DbWorker, StorageError},
};
use rusqlite::Connection;
use std::any::Any;

type Output = Box<dyn Any + Send>;
type Operation = Box<dyn FnOnce(&mut Connection) -> Result<Output, StorageError> + Send>;

macro_rules! named_jobs {
    ($($variant:ident => $function:ident),+ $(,)?) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub(super) enum Kind { $($variant),+ }

        impl Kind {
            #[deny(clippy::disallowed_methods, clippy::disallowed_types)]
            #[cfg(test)] const ALL: &'static [Kind] = &[$(Kind::$variant),+];
            pub(super) fn of(command: &Command) -> Self {
                match command {
                    $(Command::$variant(_) => Self::$variant,)+
                }
            }
        }

        $(async fn $function(db: &DbWorker, requester: Option<&'static str>, operation: Operation) -> Result<Output, StorageError> {
            db.call_with_requester(requester, move |connection| operation(connection)).await
        })+

        #[deny(clippy::disallowed_methods, clippy::disallowed_types)]
        #[cfg(test)]
        pub(super) async fn call<T, F>(db: &DbWorker, kind: Kind, operation: F) -> Result<T, StorageError>
        where T: Send + 'static, F: FnOnce(&mut Connection) -> Result<T, StorageError> + Send + 'static {
            call_with_requester(db, kind, None, operation).await
        }

        pub(super) async fn call_with_requester<T, F>(
            db: &DbWorker,
            kind: Kind,
            requester: Option<&'static str>,
            operation: F,
        ) -> Result<T, StorageError>
        where
            T: Send + 'static,
            F: FnOnce(&mut Connection) -> Result<T, StorageError> + Send + 'static,
        {
            // Keep the named job's type independent of request-specific closure types.
            let boxed: Operation = Box::new(move |connection| {
                operation(connection).map(|value| Box::new(value) as Output)
            });
            let value = match kind {
                $(Kind::$variant => $function(db, requester, boxed).await,)+
            }?;
            Ok(*value.downcast::<T>().unwrap_or_else(|_| unreachable!("job output type")))
        }
    };
}

// The exhaustive match ensures every future protocol variant gets a fixed label.
named_jobs! {
    DraftImage => draft_image, DraftSubmit => draft_submit, DraftSave => draft_save, DraftGet => draft_get, DraftList => draft_list, DraftRestore => draft_restore, OwnerShutdown => owner_shutdown, Status => status, ModelList => model_list,
    ThreadList => thread_list, ThreadActive => thread_active, ThreadGet => thread_get, ThreadSize => thread_size, ThreadBranches => thread_branches, UsageGet => usage_get,
    ArtifactAdd => artifact_add, ArtifactUpdate => artifact_update, ArtifactList => artifact_list, ArtifactGet => artifact_get, ArtifactRemove => artifact_remove,
    ServiceAdd => service_add, ServiceList => service_list, ServiceGet => service_get, ServiceSet => service_set, ServiceEndpoint => service_endpoint, ServiceStart => service_start, ServiceStop => service_stop, ServiceRemove => service_remove,
    ContextAdd => context_add, ContextList => context_list, ContextGet => context_get, ContextSet => context_set, ContextRemove => context_remove,
    ScheduleAdd => schedule_add, ScheduleSet => schedule_set, ScheduleEnable => schedule_enable, ScheduleDisable => schedule_disable, ScheduleRemove => schedule_remove,  ScheduleList => schedule_list,
    CompactList => compact_list, CompactPreview => compact_preview, ShellList => shell_list,
    ThreadImport => thread_import, ThreadCreate => thread_create, ThreadFork => thread_fork, ThreadDelete => thread_delete, ThreadDeleteSet => thread_delete_set,
    ThreadDeletePreview => thread_delete_preview, ThreadDeleteSetPreview => thread_delete_set_preview, ThreadPrune => thread_prune, ThreadRewind => thread_rewind, ThreadArchive => thread_archive,
    ThreadUnarchive => thread_unarchive, ThreadTag => thread_tag, ThreadTags => thread_tags, ThreadCwds => thread_cwds, ThreadSet => thread_set,
    MessageSend => message_send, MessageAsk => message_ask, MessageReply => message_reply, MessageIgnore => message_ignore, MessageCancel => message_cancel, MessageGet => message_get, MessageList => message_list, MessageRecipients => message_recipients, MessagePending => message_pending, IdResolve => id_resolve,
    OperationGet => operation_get, OperationCancel => operation_cancel, RunGet => run_get, RunList => run_list, RunRetry => run_retry, RunStop => run_stop,
    TurnInterrupt => turn_interrupt, ShellBackground => shell_background, TurnGet => turn_get, TurnList => turn_list, Wait => wait, EventsWait => events_wait, OutputsWindow => outputs_window, HistoryList => history_list, HistoryWindow => history_window, HistoryPendingCohort => history_pending_cohort, ConversationObserve => conversation_observe, HistoryRecall => history_recall, HistoryReceived => history_received, HistoryRead => history_read, FileRead => file_read,
    HistorySearch => history_search, HistoryRelations => history_relations, HistoryExport => history_export, ShellGet => shell_get,
    ShellRead => shell_read, ShellWrite => shell_write, ShellEof => shell_eof, ShellStop => shell_stop,
    AttachmentAdd => attachment_add, AttachmentList => attachment_list, AttachmentReload => attachment_reload, AttachmentRemove => attachment_remove,
    Compact => compact, ContextEdit => context_edit, IndexStatus => index_status,
    IndexPreview => index_preview, IndexBackfill => index_backfill, IndexRetry => index_retry,
    IndexRebuild => index_rebuild, IndexProbe => index_probe, IndexShrink => index_shrink, IndexRemove => index_remove, StorageStatus => storage_status,
    LayerAdd => layer_add, LayerList => layer_list, LayerGet => layer_get, LayerRead => layer_read, LayerUpdate => layer_update, LayerRemove => layer_remove,
    StorageCollect => storage_collect, ConfigGet => config_get, ConfigSet => config_set, ConfigAdopt => config_adopt,
    DocsSourceList => docs_source_list, DocsSourceGet => docs_source_get, DocsSourceAdd => docs_source_add, DocsSourceUpdate => docs_source_update, DocsSourceRemove => docs_source_remove,
    CredentialsSet => credentials_set, CredentialsClear => credentials_clear, ConnectionTest => connection_test, AgentTurnWait => agent_turn_wait, AgentTurnAppend => agent_turn_append, AgentTurnFinish => agent_turn_finish, AgentTurnStart => agent_turn_start, AgentBackgroundReport => agent_background_report, AgentCheckFinish => agent_check_finish, AgentProcessIssue => agent_process_issue, AgentProcessRetire => agent_process_retire,
}

// Existing mutations awaiting the bounds audit in #200. This list must only shrink.
const UNDECLARED_WRITER_BOUNDS: &[Kind] = &[
    Kind::OwnerShutdown,
    Kind::ThreadCreate,
    Kind::ThreadFork,
    Kind::ThreadDelete,
    Kind::ThreadSet,
    Kind::MessageSend,
    Kind::MessageAsk,
    Kind::MessageCancel,
    Kind::RunRetry,
    Kind::RunStop,
    Kind::AttachmentAdd,
    Kind::AttachmentRemove,
    Kind::Compact,
    Kind::ContextEdit,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Classification {
    PureRead,
    #[allow(dead_code)] // Reserved for audited bounds; #200 tracks the remaining mutations.
    MutationDeclaredBound,
    MutationExempt,
    Runtime,
}

impl Kind {
    fn classification(self) -> Classification {
        use Classification::*;
        match self {
            Kind::DraftGet
            | Kind::DraftList
            | Kind::DraftRestore
            | Kind::Status
            | Kind::ThreadList
            | Kind::ThreadActive
            | Kind::ArtifactList
            | Kind::ArtifactGet
            | Kind::ContextList
            | Kind::ContextGet
            | Kind::ScheduleList
            | Kind::ServiceGet
            | Kind::ServiceList
            | Kind::ThreadTags
            | Kind::ThreadCwds
            | Kind::ThreadGet
            | Kind::ThreadBranches
            | Kind::UsageGet
            | Kind::CompactList
            | Kind::CompactPreview
            | Kind::ShellList
            | Kind::ThreadDeletePreview
            | Kind::ThreadDeleteSetPreview
            | Kind::MessageGet
            | Kind::MessageList
            | Kind::MessagePending
            | Kind::MessageRecipients
            | Kind::IdResolve
            | Kind::OperationGet
            | Kind::RunGet
            | Kind::RunList
            | Kind::TurnGet
            | Kind::TurnList
            | Kind::HistoryList
            | Kind::HistoryWindow
            | Kind::OutputsWindow
            | Kind::HistoryPendingCohort
            | Kind::ConversationObserve
            | Kind::HistoryRecall
            | Kind::HistoryReceived
            | Kind::HistoryRead
            | Kind::HistoryRelations
            | Kind::HistoryExport
            | Kind::AttachmentList => PureRead,
            // Bounded closure (65,536 sources) in one transaction; see history::prune.
            // Rewind refuses paths over history::rewind::PATH_LIMIT nodes.
            // Archive: at most 200 IDs, descendants walk capped at 256 (control::archive).
            Kind::DraftSave
            | Kind::ArtifactAdd
            | Kind::ArtifactUpdate
            | Kind::ArtifactRemove
            | Kind::ServiceSet
            | Kind::ServiceAdd
            | Kind::ServiceStart
            | Kind::ContextAdd
            | Kind::ContextSet
            | Kind::ContextRemove
            | Kind::ScheduleAdd
            | Kind::ScheduleSet
            | Kind::ScheduleEnable
            | Kind::ScheduleDisable
            | Kind::MessageReply
            | Kind::MessageIgnore
            | Kind::ThreadPrune
            | Kind::ThreadRewind
            | Kind::ThreadArchive
            | Kind::ThreadUnarchive
            | Kind::ThreadTag
            | Kind::ThreadImport => MutationDeclaredBound,
            Kind::OwnerShutdown
            | Kind::ThreadCreate
            | Kind::ThreadFork
            | Kind::ThreadDelete
            | Kind::ThreadSet
            | Kind::MessageSend
            | Kind::MessageAsk
            | Kind::MessageCancel
            | Kind::RunRetry
            | Kind::RunStop
            | Kind::AttachmentAdd
            | Kind::AttachmentRemove
            | Kind::Compact
            | Kind::ContextEdit => MutationExempt,
            Kind::DraftImage
            | Kind::DraftSubmit
            | Kind::ServiceStop
            | Kind::ServiceRemove
            | Kind::ScheduleRemove
            | Kind::ThreadDeleteSet
            | Kind::ModelList
            | Kind::ServiceEndpoint
            | Kind::Wait
            | Kind::EventsWait
            | Kind::FileRead
            | Kind::HistorySearch
            | Kind::ShellGet
            | Kind::ShellRead
            | Kind::AttachmentReload
            | Kind::ShellWrite
            | Kind::TurnInterrupt
            | Kind::ShellBackground
            | Kind::ShellEof
            | Kind::ShellStop
            | Kind::IndexStatus
            | Kind::IndexPreview
            | Kind::IndexBackfill
            | Kind::IndexRetry
            | Kind::IndexRebuild
            | Kind::IndexProbe
            | Kind::IndexShrink
            | Kind::IndexRemove
            | Kind::StorageStatus
            | Kind::StorageCollect
            | Kind::ConfigGet
            | Kind::LayerAdd
            | Kind::LayerList
            | Kind::LayerGet
            | Kind::LayerRead
            | Kind::LayerUpdate
            | Kind::LayerRemove
            | Kind::ConfigSet
            | Kind::ConfigAdopt
            | Kind::DocsSourceGet
            | Kind::DocsSourceList
            | Kind::DocsSourceUpdate
            | Kind::DocsSourceAdd
            | Kind::DocsSourceRemove
            | Kind::CredentialsSet
            | Kind::CredentialsClear
            | Kind::OperationCancel
            | Kind::ThreadSize
            | Kind::ConnectionTest
            | Kind::AgentTurnWait
            | Kind::AgentTurnAppend
            | Kind::AgentTurnFinish
            | Kind::AgentTurnStart
            | Kind::AgentBackgroundReport
            | Kind::AgentCheckFinish
            | Kind::AgentProcessIssue
            | Kind::AgentProcessRetire => Runtime,
        }
    }
    pub(super) fn read_lane(self) -> bool {
        self.classification() == Classification::PureRead
    }
    fn declared_writer_bound(self) -> bool {
        self.classification() == Classification::MutationDeclaredBound
    }
    pub(super) fn writer_allowed(self, command: &Command) -> bool {
        !command.is_read_only()
            && (self.declared_writer_bound()
                || (self.classification() == Classification::MutationExempt
                    && UNDECLARED_WRITER_BOUNDS.contains(&self)))
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writer_bound_exemptions_are_unique_and_not_declared() {
        for (i, kind) in UNDECLARED_WRITER_BOUNDS.iter().enumerate() {
            assert!(
                !kind.declared_writer_bound(),
                "remove bound-declared kind from exemptions"
            );
            assert!(
                !UNDECLARED_WRITER_BOUNDS[..i].contains(kind),
                "duplicate exemption"
            );
        }
        assert!(Kind::HistoryExport.read_lane());
        use Classification::{MutationDeclaredBound, PureRead, Runtime};
        let service_kinds = [
            (Kind::ServiceAdd, MutationDeclaredBound),
            (Kind::ServiceList, PureRead),
            (Kind::ServiceGet, PureRead),
            (Kind::ServiceSet, MutationDeclaredBound),
            (Kind::ServiceEndpoint, Runtime),
            (Kind::ServiceStart, MutationDeclaredBound),
            (Kind::ServiceStop, Runtime),
            (Kind::ServiceRemove, Runtime),
        ];
        for (kind, expected) in service_kinds {
            assert_eq!(kind.classification(), expected, "{kind:?}");
            assert!(!UNDECLARED_WRITER_BOUNDS.contains(&kind));
        }
        let runtime_kinds = [
            Kind::ShellBackground,
            Kind::TurnInterrupt,
            Kind::AttachmentReload,
        ];
        for kind in runtime_kinds {
            assert_eq!(kind.classification(), Runtime, "{kind:?}");
            assert!(!UNDECLARED_WRITER_BOUNDS.contains(&kind));
        }
        let bounded_history_kinds = [Kind::HistoryRecall, Kind::HistoryReceived];
        assert_eq!(Kind::DraftList.classification(), PureRead);
        assert!(!UNDECLARED_WRITER_BOUNDS.contains(&Kind::DraftList));
        for kind in bounded_history_kinds {
            assert_eq!(kind.classification(), PureRead, "{kind:?}");
            assert!(!UNDECLARED_WRITER_BOUNDS.contains(&kind));
        }
    }

    #[test]
    fn every_writer_kind_has_a_bound_or_a_ratchet_exemption() {
        let writers = [
            Kind::DraftSave,
            Kind::ArtifactAdd,
            Kind::ArtifactUpdate,
            Kind::ArtifactRemove,
            Kind::MessageReply,
            Kind::MessageIgnore,
            Kind::ThreadPrune,
            Kind::ThreadRewind,
            Kind::ThreadArchive,
            Kind::ThreadUnarchive,
            Kind::ThreadTag,
            Kind::OwnerShutdown,
            Kind::ThreadCreate,
            Kind::ThreadFork,
            Kind::ThreadDelete,
            Kind::ThreadSet,
            Kind::MessageSend,
            Kind::MessageAsk,
            Kind::MessageCancel,
            Kind::RunRetry,
            Kind::RunStop,
            Kind::AttachmentAdd,
            Kind::AttachmentRemove,
            Kind::Compact,
            Kind::ContextEdit,
        ];
        for kind in writers {
            assert!(
                kind.declared_writer_bound() || UNDECLARED_WRITER_BOUNDS.contains(&kind),
                "writer kind {kind:?} has neither a bound nor a ratchet exemption"
            );
        }
        for kind in UNDECLARED_WRITER_BOUNDS {
            assert!(
                writers.contains(kind),
                "exemption is not a writer kind: {kind:?}"
            );
            assert!(
                !kind.declared_writer_bound(),
                "remove bounded kind from exemptions: {kind:?}"
            );
        }
    }

    #[test]
    fn exhaustive_read_routes_and_exemptions_match_checked_in_list() {
        let read_command = Command::Status(Default::default());
        let mutation: Command = serde_json::from_value(
            serde_json::json!({"command":"message.send","args":{"text":"test"}}),
        )
        .unwrap();
        let expected = [
            Kind::OwnerShutdown,
            Kind::ThreadCreate,
            Kind::ThreadFork,
            Kind::ThreadDelete,
            Kind::ThreadSet,
            Kind::MessageSend,
            Kind::MessageAsk,
            Kind::MessageCancel,
            Kind::RunRetry,
            Kind::RunStop,
            Kind::AttachmentAdd,
            Kind::AttachmentRemove,
            Kind::Compact,
            Kind::ContextEdit,
        ];
        let actual: Vec<_> = Kind::ALL
            .iter()
            .copied()
            .filter(|k| k.classification() == Classification::MutationExempt)
            .collect();
        assert_eq!(actual, expected);
        assert_eq!(UNDECLARED_WRITER_BOUNDS, expected);
        for kind in Kind::ALL {
            match kind.classification() {
                Classification::PureRead => {
                    assert!(kind.read_lane());
                    assert!(!kind.writer_allowed(&read_command));
                    assert!(!kind.writer_allowed(&mutation));
                }
                Classification::MutationDeclaredBound | Classification::MutationExempt => {
                    assert!(!kind.read_lane())
                }
                Classification::Runtime => {
                    assert!(!kind.read_lane());
                    assert!(!kind.writer_allowed(&mutation));
                }
            }
        }
    }

    #[test]
    fn reply_declares_its_recipient_scoped_batch_without_growing_exemptions() {
        let command: Command = serde_json::from_value(serde_json::json!({"command":"message.reply","args":{"message_id":"synthetic","text":"reply"}})).unwrap();
        assert_eq!(Kind::of(&command), Kind::MessageReply);
        assert!(Kind::MessageReply.declared_writer_bound());
        assert!(Kind::MessageReply.writer_allowed(&command));
        assert!(!UNDECLARED_WRITER_BOUNDS.contains(&Kind::MessageReply));
    }

    #[test]
    fn pure_read_is_never_allowed_on_writer() {
        let command = Command::Status(Default::default());
        assert!(command.is_read_only());
        for kind in Kind::ALL {
            assert!(
                !kind.writer_allowed(&command),
                "read was admitted as {kind:?}"
            );
        }
    }

    #[tokio::test]
    async fn labeled_jobs_preserve_values_and_storage_errors() {
        let root = tempfile::tempdir().unwrap();
        let db = DbWorker::open(root.path().join("db")).await.unwrap();
        let value = call(&db, Kind::MessageSend, |_| Ok(vec![1_u8, 2, 3]))
            .await
            .unwrap();
        assert_eq!(value, vec![1, 2, 3]);
        let error = call::<(), _>(&db, Kind::Status, |_| Err(StorageError::QueueFull))
            .await
            .unwrap_err();
        assert!(matches!(error, StorageError::QueueFull));
        db.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn slow_jobs_name_commands_without_captured_data() {
        let root = tempfile::tempdir().unwrap();
        let diagnostics = crate::diagnostics::Diagnostics::start(
            root.path().join("logs"),
            crate::config::Logging::default(),
        );
        let emitted = diagnostics.observe_emitted();
        let db = DbWorker::open(root.path().join("db")).await.unwrap();
        db.attach_diagnostics(diagnostics.clone());
        let commands: Vec<Command> = vec![
            serde_json::from_value(serde_json::json!({
                "command": "message.send", "args": {"text": "PRIVATE REQUEST BODY AND ID"}
            }))
            .unwrap(),
            Command::Status(Default::default()),
        ];
        for command in commands {
            let kind = Kind::of(&command);
            let private = "PRIVATE REQUEST BODY AND ID".to_owned();
            let clock_owner = db.clone();
            call(&db, kind, move |_| {
                assert!(!private.is_empty());
                clock_owner.advance_diagnostics_clock_for_test();
                Ok(())
            })
            .await
            .unwrap();
        }
        db.shutdown().await.unwrap();
        diagnostics.shutdown().await;
        let records: Vec<_> = emitted.try_iter().collect();
        assert!(!serde_json::to_string(&records).unwrap().contains("PRIVATE"));
        let kinds: Vec<String> = records
            .iter()
            .map(|row| {
                assert_eq!(row["ids"], serde_json::json!({}));
                assert!(row["db_job_slow"]["run_ms"].as_u64().unwrap() >= 1000);
                assert!(row["db_job_slow"]["queue_ms"].is_u64());
                row["db_job_slow"]["kind"].as_str().unwrap().to_owned()
            })
            .collect();
        for name in [
            "control.db.execute_kind.message_send",
            "control.db.execute_kind.status",
        ] {
            assert!(
                kinds.iter().any(|kind| kind == name),
                "missing {name}: {kinds:?}"
            );
        }
    }
}
