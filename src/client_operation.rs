//! Typed standalone-client requests from the UI; never Core protocol commands.

#[derive(Clone, Debug)]
pub enum ClientOperation {
    Docs(crate::docs::DocsRead),
    Config(crate::config_setup::ConfigCommand),
    Rag {
        options: crate::rag::RagOptions,
        owned_stdin: Option<String>,
    },
    Exec(crate::exec_client::ExecOptions),
}

impl ClientOperation {
    pub(crate) fn catalogue(&self) -> crate::shared::operations::OperationId {
        use crate::{
            config_setup::ConfigCommand,
            docs::DocsRead,
            rag::{RagCommand, SourceCommand},
            shared::operations::OperationId as Id,
        };
        match self {
            Self::Docs(DocsRead::List { .. }) => Id::DocsList,
            Self::Docs(DocsRead::Get { .. }) => Id::DocsGet,
            Self::Docs(DocsRead::Search { .. }) => Id::DocsSearch,
            Self::Config(ConfigCommand::Init) => Id::ConfigInit,
            Self::Config(ConfigCommand::Check) => Id::ConfigCheck,
            Self::Config(ConfigCommand::MigrateInstructions) => Id::ConfigMigrateInstructions,
            Self::Exec(_) => Id::Exec,
            Self::Rag { options, .. } => match &options.command {
                RagCommand::Init => Id::RagInit,
                RagCommand::Source {
                    command: SourceCommand::Add { .. },
                } => Id::RagSourceAdd,
                RagCommand::Source {
                    command: SourceCommand::List,
                } => Id::RagSourceList,
                RagCommand::Source {
                    command: SourceCommand::Remove { .. },
                } => Id::RagSourceRemove,
                RagCommand::Index { .. } => Id::RagIndex,
                RagCommand::Ingest { .. } => Id::RagIngest,
                RagCommand::Status => Id::RagStatus,
                RagCommand::Inspect { .. } => Id::RagInspect,
                RagCommand::Search { .. } => Id::RagSearch,
                RagCommand::Get { .. } => Id::RagGet,
            },
        }
    }

    pub(crate) fn effect(&self) -> crate::shared::operations::Effect {
        if let Self::Rag {
            options:
                crate::rag::RagOptions {
                    command: crate::rag::RagCommand::Index { dry_run, .. },
                    ..
                },
            ..
        } = self
        {
            crate::shared::operations::rag_index_effect(*dry_run)
        } else {
            self.catalogue().spec().effect
        }
    }
}
