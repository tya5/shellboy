//! Explicit repaint requests share the ordinary UI frame budget.
use super::*;
use crate::terminal_links::{LinkSnapshot, SharedLinkSnapshot};
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
use crate::ui_action::UiAction;
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
use crate::ui_update::UiUpdate;
use ratatui::backend::Backend;

#[derive(PartialEq, Eq)]
pub(super) struct HistoryPaint {
    active: String,
    anchor: ViewAnchor,
    within: usize,
    row: usize,
    area: Rect,
}

fn history_paint<H: Host>(state: &UiState<H>) -> Option<HistoryPaint> {
    if state.top_overlay().is_some() {
        return None;
    }
    let scroll = &state.view().navigation.scroll;
    Some(HistoryPaint {
        active: state.active.clone(),
        anchor: scroll.anchor.clone(),
        within: scroll.within,
        row: scroll.row(),
        area: scroll.area?,
    })
}

impl<H: Host> UiState<H> {
    fn overlay_presence(&self) -> u16 {
        [
            self.help_visible,
            self.management.is_some(),
            self.details.is_some(),
            self.operations.is_some(),
            self.models.is_some(),
            self.queue_popup.visible,
            self.thread_browser.visible(),
            self.confirmation.is_some(),
            self.lifecycle.blocks_input(),
            self.has_completions(),
        ]
        .into_iter()
        .enumerate()
        .fold(0, |mask, (bit, visible)| mask | (u16::from(visible) << bit))
    }

    pub(super) fn request_full_redraw(&mut self, key: KeyEvent) -> bool {
        if !key_matches("Ctrl+L", key)
            || !crate::key_matches::unbound(key, self.send_key(), self.newline_keys())
        {
            return false;
        }
        self.full_redraw_requested = true;
        self.dirty = true;
        true
    }
    pub(super) fn draw_due(
        &self,
        mode_changed: bool,
        elapsed: Duration,
        frame_time: Duration,
    ) -> bool {
        self.dirty
            && (!self.selection_mode || mode_changed || self.full_redraw_requested)
            && (mode_changed || elapsed >= frame_time)
    }
}

pub(super) fn draw_terminal<B: Backend, H: Host>(
    terminal: &mut Terminal<B>,
    state: &mut UiState<H>,
    links: &SharedLinkSnapshot,
) -> Result<(), B::Error> {
    let overlays = state.overlay_presence();
    let overlay_closed = state.painted_overlays & !overlays != 0;
    let full_redraw =
        state.full_redraw_requested || (H::clean_redraw(&state.config) && overlay_closed);
    if full_redraw {
        // Ratatui's clear() queries the physical cursor and can wait for a DSR
        // reply. Its fullscreen resize path performs the same screen/buffer
        // invalidation without that query. Keep the exact existing viewport;
        // the next draw restores the composer cursor and OSC 8 metadata.
        let area = terminal.get_frame().area();
        terminal.resize(area)?;
    }
    let mut history = None;
    terminal.draw(|frame| {
        draw(frame, state);
        history = history_paint(state);
        let repaint_rows = if H::clean_redraw(&state.config) && !full_redraw {
            match (&state.painted_history, &history) {
                (Some(previous), Some(current)) if previous != current => {
                    let area = current.area.intersection(frame.area());
                    Some(Rect::new(
                        frame.area().x,
                        area.y.saturating_add(1),
                        frame.area().width,
                        area.height.saturating_sub(2),
                    ))
                }
                _ => None,
            }
        } else {
            None
        };
        *links.borrow_mut() = LinkSnapshot {
            buffer: frame.buffer_mut().clone(),
            regions: state.visible_links.clone(),
            repaint_rows: repaint_rows.into(),
        };
    })?;
    state.painted_history = history;
    state.painted_overlays = overlays;
    state.full_redraw_requested = false;
    Ok(())
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::test_host::{Facts, TestHost};
    use ratatui::{backend::TestBackend, buffer::Cell};
    use std::{cell::RefCell, rc::Rc};

    fn repaint() -> Event {
        Event::Key(KeyEvent::new(KeyCode::Char('l'), KeyModifiers::CONTROL))
    }
    #[test]
    fn completed_idle_has_no_animation_and_no_unsolicited_frame() {
        let mut ui = UiState::<TestHost>::new(&Facts::default(), std::env::temp_dir());
        ui.dirty = false;
        assert!(!shellboy_protocol::activity::ActivityPhase::is_active(
            shellboy_protocol::activity::ActivityPhase::Completed
        ));
        let frame = Duration::from_millis(100);
        for _ in 0..100 {
            assert!(!ui.draw_due(false, frame, frame));
        }
    }
    #[test]
    fn redraw_restores_foreign_cells_without_changing_any_input_owner() {
        for owner in [
            "composer",
            "help",
            "threads",
            "details",
            "operations",
            "models",
            "management",
            "confirmation",
            "selection",
            "shutdown",
        ] {
            let config = Facts {
                configured: true,
                ..Facts::default()
            };
            let mut ui = UiState::<TestHost>::new(&config, std::env::temp_dir());
            ui.insert("keep this draft\n日本語", false);
            ui.view_mut().navigation.anchor = ViewAnchor {
                node_id: Some("retained".into()),
                char_offset: 37,
            };
            ui.view_mut().navigation.select_reading();
            ui.input_notice = Some("preserve existing notice");
            match owner {
                "help" => {
                    ui.slash("/help");
                }
                "threads" => {
                    ui.slash("/threads");
                }
                "details" => {
                    ui.event(Event::Key(KeyEvent::new(KeyCode::F(6), KeyModifiers::NONE)));
                }
                "operations" => {
                    ui.event(Event::Key(KeyEvent::new(KeyCode::F(8), KeyModifiers::NONE)));
                }
                "models" => {
                    ui.slash("/models");
                }
                "management" => ui.apply(UiUpdate::StructuredManagement {
                    work_status: false,
                    request_id: 1,
                    title: "fixture".into(),
                    omitted: false,
                    fields: vec![],
                }),
                "confirmation" => ui.set_confirmation(Confirmation::ForceQuit),
                "selection" => ui.selection_mode = true,
                "shutdown" => ui.lifecycle.begin(),
                _ => {}
            }
            let draft = ui.view().draft.clone();
            let anchor = ui.view().navigation.anchor.clone();
            let overlay = ui.top_overlay();
            let selected = ui.thread_selection();
            let fixed = ui.selection_mode;
            let notice = ui.input_notice;
            let snapshot = Rc::new(RefCell::new(LinkSnapshot::default()));
            let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
            draw_terminal(&mut terminal, &mut ui, &snapshot).unwrap();
            let clean = terminal.backend().buffer().clone();
            // Change the real backend without updating Ratatui's prior frame.
            let foreign = Cell::new("#");
            terminal
                .backend_mut()
                .draw(std::iter::once((79, 10, &foreign)))
                .unwrap();
            assert_ne!(terminal.backend().buffer(), &clean, "{owner}");
            draw_terminal(&mut terminal, &mut ui, &snapshot).unwrap();
            assert_ne!(
                terminal.backend().buffer(),
                &clean,
                "ordinary diff cannot repair {owner}"
            );
            assert!(
                ui.event(repaint()).is_empty(),
                "no model or DB action for {owner}"
            );
            draw_terminal(&mut terminal, &mut ui, &snapshot).unwrap();
            assert_eq!(terminal.backend().buffer(), &clean, "{owner}");
            assert_eq!(ui.view().draft, draft, "{owner}");
            assert_eq!(ui.view().navigation.anchor, anchor, "{owner}");
            assert_eq!(ui.top_overlay(), overlay, "{owner}");
            assert_eq!(ui.thread_selection(), selected, "{owner}");
            assert_eq!(ui.selection_mode, fixed, "{owner}");
            assert_eq!(ui.input_notice, notice, "{owner}");
            assert!(!ui.view().navigation.follow(), "{owner}");
        }
    }
    #[test]
    fn selection_redraw_displays_updates_received_while_frozen_then_freezes_again() {
        let mut ui = UiState::<TestHost>::new(&Facts::default(), std::env::temp_dir());
        ui.select_thread("fixture-thread".into());
        ui.insert("retained draft", false);
        let generation = ui.view().generation;
        let update = |text: &str, read_revision| UiUpdate::History {
            pending: Default::default(),
            read_revision,
            thread_id: "fixture-thread".into(),
            generation,
            nodes: vec![crate::history_node::UiNode {
                node_id: "answer".into(),
                role: "assistant".into(),
                text: text.into(),
                total_chars: text.chars().count(),
                ..Default::default()
            }],
            before_cursor: None,
            append: false,
            first_ordinal: 0,
            selection_revision: 0,
            total_nodes: 1,
        };
        ui.apply(update("BEFORE_FREEZE", 1));
        ui.event(Event::Key(KeyEvent::new(KeyCode::F(2), KeyModifiers::NONE)));
        let links = Rc::new(RefCell::new(LinkSnapshot::default()));
        let mut terminal = Terminal::new(TestBackend::new(100, 24)).unwrap();
        draw_terminal(&mut terminal, &mut ui, &links).unwrap();
        let frozen = terminal.backend().buffer().clone();
        let draft = ui.view().draft.clone();
        let follow = ui.view().navigation.follow();
        let frame = Duration::from_millis(100);
        ui.dirty = false;

        let (sender, updates) = std::sync::mpsc::sync_channel(2);
        sender.send(update("ARRIVED_WHILE_FROZEN", 2)).unwrap();
        ui.drain_updates(&updates);
        assert!(!ui.draw_due(false, frame, frame));
        assert_eq!(terminal.backend().buffer(), &frozen);
        assert!(ui.event(repaint()).is_empty());
        assert!(ui.draw_due(false, frame, frame));
        draw_terminal(&mut terminal, &mut ui, &links).unwrap();
        let refreshed = terminal.backend().buffer().clone();
        let mut shown = String::new();
        for y in 0..refreshed.area.height {
            let mut x = 0;
            while x < refreshed.area.width {
                let symbol = refreshed[(x, y)].symbol();
                shown.push_str(symbol);
                x += unicode_width::UnicodeWidthStr::width(symbol).max(1) as u16;
            }
            shown.push('\n');
        }
        assert!(shown.contains("ARRIVED_WHILE_FROZEN"));
        assert!(shown.contains("Pinned"));
        assert!(!shown.contains("BEFORE_FREEZE"));
        assert_eq!(ui.view().draft, draft);
        assert_eq!(ui.view().navigation.follow(), follow);
        assert!(ui.selection_mode);

        sender.send(update("AFTER_MANUAL_REDRAW", 3)).unwrap();
        ui.drain_updates(&updates);
        assert!(!ui.draw_due(false, frame, frame));
        assert_eq!(terminal.backend().buffer(), &refreshed);
    }
    #[test]
    fn configured_send_and_newline_win_and_help_explains_the_conflict() {
        for send in [true, false] {
            let mut config = Facts {
                language: shellboy_protocol::startup::UiLanguage::Ja,
                ..Default::default()
            };
            if send {
                config.send_key = "cTrL+l".into();
            } else {
                config.newline_keys = vec!["Ctrl+L".into()];
            }
            let help = help::guide::<TestHost>(&config, &config.newline_keys)
                .lines(160)
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join("\n");
            assert!(help.contains("画面再描画は無効") && help.contains("設定と重複"));
            let mut ui = UiState::<TestHost>::new(&config, std::env::temp_dir());
            ui.insert("preserved", false);
            let actions = ui.event(repaint());
            assert!(!ui.full_redraw_requested);
            if send {
                assert!(
                    actions
                        .iter()
                        .any(|a| matches!(a, UiAction::Send { text, .. } if text=="preserved"))
                );
            } else {
                assert!(actions.is_empty());
                assert_eq!(ui.view().draft.text, "preserved\n");
            }
        }
    }
    #[test]
    fn repeated_redraw_is_coalesced_under_the_frame_budget_even_while_selection_is_fixed() {
        let mut ui = UiState::<TestHost>::new(&Facts::default(), std::env::temp_dir());
        ui.selection_mode = true;
        let frame = Duration::from_millis(100);
        assert!(!ui.draw_due(false, frame, frame));
        for _ in 0..100 {
            assert!(ui.event(repaint()).is_empty());
        }
        assert!(!ui.draw_due(false, frame - Duration::from_nanos(1), frame));
        assert!(ui.draw_due(false, frame, frame));
        let snapshot = Rc::new(RefCell::new(LinkSnapshot::default()));
        let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
        draw_terminal(&mut terminal, &mut ui, &snapshot).unwrap();
        assert!(ui.selection_mode);
        assert!(!ui.full_redraw_requested);
        assert!(!ui.draw_due(false, frame, frame));
        let mut release = KeyEvent::new(KeyCode::Char('l'), KeyModifiers::CONTROL);
        release.kind = KeyEventKind::Release;
        assert!(ui.event(Event::Key(release)).is_empty());
        assert!(!ui.full_redraw_requested);
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod clean_tests;
