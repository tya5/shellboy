use crate::client_operation::ClientOperation;
use crossterm::event::KeyEvent;
use serde_json::Value;
pub(super) use shellboy_tui::branch_panel::BranchPanel;
use shellboy_tui::branch_panel::Outcome;
use shellboy_tui::i18n::local;
use shellboy_tui::ui_action::UiAction;

#[cfg(test)]
mod tests;

impl super::UiState {
    /// Open the panel and ask for the first page (a read on the DB worker).
    pub(super) fn open_branches(
        &mut self,
        thread: Option<String>,
    ) -> Vec<UiAction<ClientOperation>> {
        let Some(thread_id) = thread.or_else(|| self.view().thread_id.clone()) else {
            return self.command_error(local!(
                crate::tui_host::language(&self.config),
                "/branches は保存済みの会話で使えます",
                "/branches needs a saved conversation"
            ));
        };
        self.next_branches_request += 1;
        let request_id = self.next_branches_request;
        self.branches = Some(BranchPanel::new(
            crate::tui_host::language(&self.config),
            thread_id.clone(),
            request_id,
        ));
        vec![UiAction::LoadBranches {
            thread_id,
            request_id,
            cursor: None,
        }]
    }
    pub(super) fn branches_loaded(
        &mut self,
        request_id: u64,
        append: bool,
        result: Result<Value, String>,
    ) {
        let Some(panel) = self.branches.as_mut() else {
            return;
        };
        if panel.request_id != request_id {
            return;
        }
        match result {
            Ok(value) => panel.accept(&value, append),
            Err(message) => panel.fail(message),
        }
    }
    pub(super) fn branches_key(&mut self, key: KeyEvent) -> Vec<UiAction<ClientOperation>> {
        let Some(panel) = self.branches.as_mut() else {
            return vec![];
        };
        panel.set_language(crate::tui_host::language(&self.config));
        match panel.key(key) {
            Outcome::None => vec![],
            Outcome::Close => {
                self.branches = None;
                vec![]
            }
            Outcome::Load { cursor } => {
                self.next_branches_request += 1;
                let request_id = self.next_branches_request;
                panel.begin_page(request_id);
                vec![UiAction::LoadBranches {
                    thread_id: panel.viewed.clone(),
                    request_id,
                    cursor: Some(cursor),
                }]
            }
            Outcome::Open(thread_id) => {
                let viewed = panel.viewed.clone();
                self.branches = None;
                if thread_id == viewed && self.view().thread_id.as_deref() == Some(&viewed) {
                    vec![]
                } else {
                    self.select_thread(thread_id)
                }
            }
            Outcome::Fork { thread_id, node_id } => {
                self.branches = None;
                vec![UiAction::Command(shellboy_protocol::Command::ThreadFork(
                    shellboy_protocol::command_args::ThreadForkArgs {
                        agents: None,
                        thread_id,
                        node_id,
                        cwd: None,
                    },
                ))]
            }
            Outcome::Prune { thread_id, node_id } => {
                // Prune is irreversible: the existing form opens with the dry run
                // preselected and this branch's tip as the boundary.
                self.branches = None;
                let mut context = self.operation_context(true);
                context.thread = thread_id;
                context.node = node_id;
                let mut operations = super::operations::Operations::new(context);
                operations.set_language(crate::tui_host::language(&self.config));
                operations.select(shellboy_tui::operation_kind::OpKind::ThreadPrune);
                self.invalidate_management();
                self.operations = Some(operations);
                vec![]
            }
        }
    }
}
