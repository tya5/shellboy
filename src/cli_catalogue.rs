use crate::shared::operations::*;

mod cli_bindings;
pub(crate) static CLI_BINDINGS: std::sync::LazyLock<Vec<CliBinding>> =
    std::sync::LazyLock::new(cli_bindings::build);

pub(crate) fn alias_paths(id: OperationId) -> impl Iterator<Item = &'static [&'static str]> {
    CLI_BINDINGS
        .iter()
        .filter(move |binding| binding.operation == id && binding.alias_of.is_some())
        .map(|binding| binding.path)
}

pub(crate) fn experimental_operations() -> std::collections::BTreeMap<String, Stability> {
    EXPERIMENTAL
        .iter()
        .map(|id| (id.primary_cli().path.join("."), Stability::Experimental))
        .collect()
}

impl OperationId {
    pub(crate) fn primary_cli(self) -> &'static CliBinding {
        CLI_BINDINGS
            .iter()
            .find(|binding| binding.operation == self && binding.alias_of.is_none())
            .expect("every operation has one primary CLI path")
    }
}

impl OperationSpec {
    pub(crate) fn field(&self, id: FieldId) -> Option<OperationField> {
        if !self.fields.contains(&id) {
            return None;
        }
        let field = FIELD_SPECS
            .iter()
            .find(|field| field.id == id)
            .expect("every typed field has metadata");
        let args = &self.id.primary_cli().arguments;
        let cli_default = args
            .iter()
            .filter(|arg| arg.field == id && (arg.takes_value || field.kind == FieldType::Boolean))
            .find_map(|arg| arg.default.as_deref());
        let tui_default = if self.id == OperationId::Wait && id == FieldId::SettlementStates {
            Some(DEFAULT_SETTLEMENT_STATES)
        } else if id == FieldId::CompactAction {
            Some("deferred")
        } else if id == FieldId::Limit
            && matches!(
                self.id,
                OperationId::ThreadList
                    | OperationId::ThreadTags
                    | OperationId::ThreadCwds
                    | OperationId::HistoryList
            )
        {
            Some("20")
        } else {
            cli_default
        };
        let default_origin = match (self.id, id) {
            (
                OperationId::ThreadCreate,
                FieldId::Cwd
                | FieldId::Agents
                | FieldId::Connection
                | FieldId::Model
                | FieldId::Effort,
            ) => DefaultOrigin::ParentOrOwnerDefaults,
            (OperationId::Exec, FieldId::Cwd) => DefaultOrigin::ProcessCwd,
            (OperationId::HistorySearch, FieldId::Thread) => DefaultOrigin::None,
            (OperationId::ThreadList, FieldId::Cwd) => DefaultOrigin::None,
            (OperationId::ShellRead, FieldId::Encoding) => DefaultOrigin::SavedShellEncoding,
            (OperationId::Wait, FieldId::Conditions) => DefaultOrigin::SelectedTurn,
            _ => field.default_origin,
        };
        let choices = if id == FieldId::CompactAction {
            vec![
                "deferred", "maximal", "spill", "summary", "trim", "omit", "restore",
            ]
        } else if id == FieldId::SpillPolicy {
            vec!["on", "off", ""]
        } else if id == FieldId::AttachmentKind {
            vec!["file", "image"]
        } else if id == FieldId::Awaiting {
            vec!["human"]
        } else {
            args.iter()
                .filter(|arg| arg.field == id)
                .find(|arg| !arg.choices.is_empty())
                .map(|arg| arg.choices.iter().map(String::as_str).collect())
                .unwrap_or_default()
        };
        Some(OperationField {
            field,
            default_origin,
            cli_default,
            tui_default,
            choices,
        })
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
pub(crate) mod catalogue_tests;
