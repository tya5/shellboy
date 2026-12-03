#[path = "../../branch_panel/test_facts.rs"]
mod test_facts;
use crate::client_operation::ClientOperation;
use crossterm::event::KeyCode;
use shellboy_tui::ui_action::UiAction;
use shellboy_tui::ui_update::UiUpdate;
use test_facts::{key, sample};

use crate::protocol::Command;
use crate::ui::UiState;

fn state() -> UiState {
    let mut config = crate::config::Config {
        default_connection: Some("fixture".into()),
        ..crate::config::Config::default()
    };
    config.connections.insert(
        "fixture".into(),
        crate::config::Connection {
            base_url: "http://127.0.0.1:9/v1".into(),
            ..Default::default()
        },
    );
    UiState::new(&config, std::path::PathBuf::from("/"))
}
fn open(ui: &mut UiState) -> u64 {
    let actions = ui.slash("/branches r");
    let request_id = match &actions[..] {
        [
            UiAction::LoadBranches {
                thread_id,
                request_id,
                cursor: None,
            },
        ] if thread_id == "r" => *request_id,
        other => panic!("expected one LoadBranches, got {}", other.len()),
    };
    ui.apply(UiUpdate::BranchesLoaded {
        request_id,
        append: false,
        result: Ok(sample()),
    });
    request_id
}

#[test]
fn slash_and_the_f8_operation_open_the_panel_with_one_bounded_read() {
    let mut ui = state();
    assert!(
        ui.slash("/branches").is_empty(),
        "no saved conversation: an error, no read"
    );
    assert!(ui.branches.is_none());
    open(&mut ui);
    assert!(ui.branches.is_some());
    assert_eq!(
        ui.top_overlay(),
        Some(crate::ui::overlay::Overlay::Branches)
    );
    let mut ui = state();
    let actions = ui.execute_operation(Command::ThreadBranches(
        crate::protocol::ThreadBranchesArgs {
            thread_id: Some("r".into()),
            limit: 50,
            cursor: None,
        },
    ));
    assert!(
        matches!(&actions[..], [UiAction::LoadBranches { thread_id, cursor: None, .. }] if thread_id == "r")
    );
}

#[test]
fn stale_pages_are_ignored_and_errors_are_shown() {
    let mut ui = state();
    let render = |ui: &UiState| {
        let mut terminal =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(100, 24)).unwrap();
        terminal
            .draw(|frame| ui.branches.as_ref().unwrap().draw(frame, frame.area()))
            .unwrap();
        terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .map(|cell| cell.symbol())
            .collect::<String>()
    };
    let id = open(&mut ui);
    ui.apply(UiUpdate::BranchesLoaded {
        request_id: id + 7,
        append: false,
        result: Err("stale".into()),
    });
    let screen = render(&ui);
    assert!(
        screen.contains("make CI pass") && !screen.contains("stale"),
        "{screen}"
    );
    ui.apply(UiUpdate::BranchesLoaded {
        request_id: id,
        append: false,
        result: Err("storage busy".into()),
    });
    let screen = render(&ui);
    assert!(
        screen.contains("make CI pass") && screen.contains("storage busy"),
        "{screen}"
    );
}

#[test]
fn enter_opens_the_selected_branch_and_closes_the_panel() {
    let mut ui = state();
    open(&mut ui);
    ui.event(crossterm::event::Event::Key(key(KeyCode::Down)));
    let actions = ui.event(crossterm::event::Event::Key(key(KeyCode::Enter)));
    assert!(ui.branches.is_none());
    assert!(
        actions
            .iter()
            .any(|a| matches!(a, UiAction::SelectThread { thread_id, .. } if thread_id == "a"))
            || ui.view().thread_id.as_deref() == Some("a"),
        "the branch Thread is opened"
    );
}

#[test]
fn fork_sends_thread_fork_from_the_branch_tip() {
    let mut ui = state();
    open(&mut ui);
    ui.event(crossterm::event::Event::Key(key(KeyCode::Down)));
    let actions = ui.event(crossterm::event::Event::Key(key(KeyCode::Char('f'))));
    assert!(ui.branches.is_none());
    fn command(action: &UiAction<ClientOperation>) -> Option<&Command> {
        match action {
            UiAction::ManagementIntent { action, .. }
            | UiAction::SubmittedCommand { action, .. } => command(action),
            UiAction::Manage(command) | UiAction::Command(command) => Some(command),
            _ => None,
        }
    }
    match actions.iter().filter_map(command).collect::<Vec<_>>()[..] {
        [Command::ThreadFork(args)] => {
            assert_eq!(args.thread_id, "a");
            assert_eq!(args.node_id, "tip-a");
        }
        _ => panic!("expected ThreadFork, got {} actions", actions.len()),
    }
}

#[test]
fn prune_opens_the_existing_form_with_the_dry_run_and_the_branch_tip() {
    let mut ui = state();
    open(&mut ui);
    ui.event(crossterm::event::Event::Key(key(KeyCode::Down)));
    let actions = ui.event(crossterm::event::Event::Key(key(KeyCode::Char('p'))));
    assert!(
        actions.is_empty(),
        "nothing is pruned from the panel itself"
    );
    assert!(ui.branches.is_none());
    let operations = ui.operations.as_ref().expect("the prune form");
    let (kind, values) = operations
        .open_form_values(&["thread", "before", "dry_run"])
        .expect("form is open");
    assert_eq!(kind, shellboy_tui::operation_kind::OpKind::ThreadPrune);
    assert_eq!(values, ["a", "tip-a", "true"]);
}

#[test]
fn esc_closes_and_the_panel_blocks_composer_input() {
    let mut ui = state();
    open(&mut ui);
    assert!(!ui.composer_active());
    ui.event(crossterm::event::Event::Key(key(KeyCode::Esc)));
    assert!(ui.branches.is_none());
    assert!(ui.composer_active());
}
