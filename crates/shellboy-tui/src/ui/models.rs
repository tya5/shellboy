//! A live model picker; no built-in model/capability catalog.
use super::i18n::local;
use super::*;
use crate::client_operation::ClientOperation;
use shellboy_protocol::command_args::ThreadSetArgs;
use shellboy_protocol::startup::UiLanguage;
use shellboy_tui::ui_action::UiAction;

pub(super) struct ModelPicker {
    language: UiLanguage,
    paint: std::cell::Cell<Option<popup::PaintBounds>>,
    filtered_indices: Vec<usize>,
    request: u64,
    connection: String,
    current: Option<String>,
    models: Vec<String>,
    query: String,
    selected: usize,
    loading: bool,
    error: Option<String>,
    captured_at: Option<chrono::DateTime<chrono::Utc>>,
    last_attempt_at: Option<chrono::DateTime<chrono::Utc>>,
    notice_scroll: Option<u16>,
}
enum Outcome {
    None,
    Close,
    Reload(String),
    Copy(String),
    Select { connection: String, model: String },
}
fn notice_height(body_height: u16) -> u16 {
    // Keep two rows for the selected model's bounded head and tail preview.
    body_height.saturating_sub(2).min(3)
}
impl ModelPicker {
    fn footer(&self) -> String {
        crate::ui::text_width::glyphs::controls(local!(
            self.language,
            "Esc 戻る | Enter 変更\n^v 選択 | Ctrl+R 再取得 | Ctrl+Y コピー",
            "Esc Back | Enter Change\n^v Select | Ctrl+R Refresh | Ctrl+Y Copy"
        ))
    }
    fn notice_text(&self, notice: &shellboy_tui::observation_notice::ObservationNotice) -> String {
        use shellboy_tui::observation_notice::{Freshness, NextAction, ObservationKind};
        if self.language == UiLanguage::Ja {
            return crate::ui::text_width::glyphs::decorate(&notice.text());
        }
        let state = match (notice.kind, notice.freshness) {
            (ObservationKind::Models, Freshness::Captured) => {
                "The saved model list reflects its capture time."
            }
            (ObservationKind::Models, Freshness::Stale) => {
                "The model list may be stale while refresh is running."
            }
            (ObservationKind::Models, Freshness::FailedRefresh) => {
                "Refresh failed; the previous model list is shown."
            }
            (ObservationKind::Models, Freshness::Unavailable) => {
                "The model list has not been captured."
            }
            (_, Freshness::Captured) => "The saved result reflects its capture time.",
            (_, Freshness::Stale) => "The saved result may be stale.",
            (_, Freshness::FailedRefresh) => "Refresh failed; the previous result is shown.",
            (_, Freshness::Unavailable) => "The observed scope is unavailable.",
        };
        let time = |value: chrono::DateTime<chrono::Utc>| {
            value.to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
        };
        let timing = match (notice.captured_at, notice.last_attempt_at) {
            (Some(captured), Some(attempted)) => format!(
                "Captured at {}; last requested at {}.",
                time(captured),
                time(attempted)
            ),
            (Some(captured), None) => format!("Captured at {}.", time(captured)),
            (None, Some(attempted)) => format!(
                "Capture time unavailable; last requested at {}.",
                time(attempted)
            ),
            (None, None) => "Capture and request times are unavailable.".into(),
        };
        if notice.next_action == NextAction::RefreshModels {
            format!("{state}\n{timing}\nPress Ctrl+R to refresh.")
        } else {
            format!("{state}\n{timing}")
        }
    }
    fn key(&mut self, key: KeyEvent, area: Rect) -> Outcome {
        let title = local!(self.language, "モデル一覧", "Models");
        let body_height = popup::body_area(area, title, &self.footer(), None).height;
        let page = usize::from(body_height.saturating_sub(notice_height(body_height)))
            .saturating_sub(1)
            .max(1);
        if key.code == KeyCode::Char('t') && key.modifiers.contains(KeyModifiers::CONTROL) {
            self.notice_scroll = self.notice_scroll.is_none().then_some(0);
            return Outcome::None;
        }
        if let Some(scroll) = &mut self.notice_scroll {
            match key.code {
                KeyCode::Esc => self.notice_scroll = None,
                KeyCode::Up => *scroll = scroll.saturating_sub(1),
                KeyCode::Down => *scroll = scroll.saturating_add(1).min(512),
                KeyCode::PageUp => *scroll = scroll.saturating_sub(body_height.max(1)),
                KeyCode::PageDown => *scroll = scroll.saturating_add(body_height.max(1)).min(512),
                _ => {}
            }
            return Outcome::None;
        }
        if key.code == KeyCode::Esc {
            return Outcome::Close;
        }
        if key.code == KeyCode::Char('r') && key.modifiers.contains(KeyModifiers::CONTROL) {
            return if self.loading {
                Outcome::None
            } else {
                Outcome::Reload(self.connection.clone())
            };
        }
        if key.code == KeyCode::Char('y') && key.modifiers.contains(KeyModifiers::CONTROL) {
            if !self.loading
                && self.error.is_none()
                && let Some(model) = self.filtered().get(self.selected)
            {
                return Outcome::Copy((*model).clone());
            }
            return Outcome::None;
        }
        match key.code {
            KeyCode::Up => self.selected = self.selected.saturating_sub(1),
            KeyCode::Down => {
                self.selected = (self.selected + 1).min(self.filtered().len().saturating_sub(1))
            }
            KeyCode::PageUp => self.selected = self.selected.saturating_sub(page),
            KeyCode::PageDown => {
                self.selected = (self.selected + page).min(self.filtered().len().saturating_sub(1))
            }
            KeyCode::Backspace => {
                let boundary = prev_grapheme(&self.query, self.query.len());
                self.query.truncate(boundary);
                self.rebuild_filter();
                self.selected = 0;
            }
            KeyCode::Char(c)
                if !key
                    .modifiers
                    .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
            {
                self.paste(&c.to_string())
            }
            KeyCode::Enter if !self.loading && self.error.is_none() => {
                if let Some(model) = self.filtered().get(self.selected) {
                    let (connection, model) = (self.connection.clone(), (*model).clone());
                    return Outcome::Select { connection, model };
                }
            }
            _ => {}
        }
        Outcome::None
    }

    pub(super) fn accept(
        &mut self,
        request: u64,
        completed_at: chrono::DateTime<chrono::Utc>,
        result: Result<Vec<String>, String>,
    ) {
        if request != self.request || !self.loading {
            return;
        }
        self.paint.set(None);
        self.loading = false;
        self.last_attempt_at = Some(completed_at);
        match result {
            Ok(models) => {
                self.captured_at = Some(completed_at);
                self.models = models;
                self.rebuild_filter();
                self.selected = self
                    .current
                    .as_ref()
                    .and_then(|current| self.filtered().iter().position(|id| *id == current))
                    .unwrap_or(0);
                self.error = None;
            }
            Err(error) => self.error = Some(error),
        }
    }
    fn rebuild_filter(&mut self) {
        let query = self.query.to_lowercase();
        self.filtered_indices = self
            .models
            .iter()
            .enumerate()
            .filter_map(|(index, model)| model.to_lowercase().contains(&query).then_some(index))
            .collect();
    }
    fn filtered(&self) -> Vec<&String> {
        self.filtered_indices
            .iter()
            .filter_map(|index| self.models.get(*index))
            .collect()
    }
    pub(super) fn paint_bounds(&self) -> Option<popup::PaintBounds> {
        self.paint.get()
    }
    pub(super) fn wheel(&mut self, delta: isize) -> bool {
        if let Some(scroll) = &mut self.notice_scroll {
            let next = scroll
                .saturating_add_signed(delta.clamp(-512, 512) as i16)
                .min(512);
            let changed = *scroll != next;
            *scroll = next;
            return changed;
        }
        if self.loading || self.error.is_some() {
            return false;
        }
        let old = self.selected;
        self.selected = popup::move_selection(old, delta, self.filtered_indices.len());
        old != self.selected
    }
    pub(super) fn paste(&mut self, text: &str) {
        if self.notice_scroll.is_some() {
            return;
        }
        let available = 256usize.saturating_sub(self.query.chars().count());
        self.query
            .extend(text.chars().filter(|c| !c.is_control()).take(available));
        self.selected = 0;
        self.rebuild_filter();
    }
    pub(super) fn draw(&self, frame: &mut Frame<'_>, area: Rect) {
        let sep = crate::ui::text_width::glyphs::separator();
        let filtered = self.filtered();
        let notice = shellboy_tui::observation_notice::ObservationNotice {
            kind: shellboy_tui::observation_notice::ObservationKind::Models,
            captured_at: self.captured_at,
            last_attempt_at: self.last_attempt_at,
            freshness: if self.captured_at.is_none() {
                shellboy_tui::observation_notice::Freshness::Unavailable
            } else if self.loading {
                shellboy_tui::observation_notice::Freshness::Stale
            } else if self.error.is_some() {
                shellboy_tui::observation_notice::Freshness::FailedRefresh
            } else {
                shellboy_tui::observation_notice::Freshness::Captured
            },
            next_action: if self.loading {
                shellboy_tui::observation_notice::NextAction::None
            } else {
                shellboy_tui::observation_notice::NextAction::RefreshModels
            },
            confirmation_enabled: false,
        };
        let position = if filtered.is_empty() {
            0
        } else {
            self.selected + 1
        };
        let count = filtered.len();
        let context = match (self.language, count) {
            (UiLanguage::En, 1) => format!(
                "{}{sep}Filter: {}{sep}{position} / 1 model",
                self.connection, self.query
            ),
            (UiLanguage::En, _) => format!(
                "{}{sep}Filter: {}{sep}{position} / {count} models",
                self.connection, self.query
            ),
            (UiLanguage::Ja, _) => format!(
                "{}{sep}絞込み: {}{sep}{position} / {count}件",
                self.connection, self.query
            ),
        };
        use super::text_width::UnicodeWidthStr;
        let available = popup::body_area(area, &context, &self.footer(), None).width as usize;
        let context = if context.as_str().width() > available {
            match (self.language, count) {
                (UiLanguage::En, 1) => format!(
                    "{position} / 1 model{sep}{}{sep}Filter: {}",
                    self.connection, self.query
                ),
                (UiLanguage::En, _) => format!(
                    "{position} / {count} models{sep}{}{sep}Filter: {}",
                    self.connection, self.query
                ),
                (UiLanguage::Ja, _) => format!(
                    "{position} / {count}件{sep}{}{sep}絞込み: {}",
                    self.connection, self.query
                ),
            }
        } else {
            context
        };
        let title = local!(self.language, "Ctrl+T 情報", "Ctrl+T Details");
        let body = popup::panel_recorded(frame, area, title, &context, &self.footer(), &self.paint);
        let notice_text = self.notice_text(&notice);
        if let Some(scroll) = self.notice_scroll {
            let captured = self.captured_at.map_or_else(
                || local!(self.language, "取得時刻なし", "Capture time unavailable").to_owned(),
                |time| {
                    if body.width < 24 {
                        match self.language {
                            UiLanguage::En => format!(
                                "Captured UTC\n{}",
                                time.format("%Y-%m-%d\n%H:%M:%S\n%.3f UTC")
                            ),
                            UiLanguage::Ja => {
                                format!("取得 UTC\n{}", time.format("%Y-%m-%d\n%H:%M:%S\n%.3f UTC"))
                            }
                        }
                    } else {
                        let timestamp = time.to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
                        match self.language {
                            UiLanguage::En => format!("Captured UTC {timestamp}"),
                            UiLanguage::Ja => format!("取得 UTC {timestamp}"),
                        }
                    }
                },
            );
            frame.render_widget(
                Paragraph::new(format!("{captured}\n{notice_text}"))
                    .wrap(Wrap { trim: false })
                    .scroll((scroll, 0)),
                body,
            );
            return;
        }
        let notice_height = notice_height(body.height);
        frame.render_widget(
            Paragraph::new(notice_text).wrap(Wrap { trim: false }),
            Rect::new(body.x, body.y, body.width, notice_height),
        );
        let body = Rect::new(
            body.x,
            body.y + notice_height,
            body.width,
            body.height - notice_height,
        );
        if self.loading && self.captured_at.is_none() {
            frame.render_widget(
                Paragraph::new(crate::ui::text_width::glyphs::localized!(
                    self.language,
                    "モデル一覧を取得中…",
                    "モデル一覧を取得中.",
                    "Loading models…",
                    "Loading models."
                ))
                .style(Style::default().fg(theme::ACCENT)),
                body,
            );
        } else if self.captured_at.is_none()
            && let Some(error) = &self.error
        {
            frame.render_widget(
                Paragraph::new(match self.language {
                    UiLanguage::En => format!("Could not retrieve models: {error}\nCtrl+R Refresh"),
                    UiLanguage::Ja => format!("取得できません: {error}\nCtrl+Rで再取得"),
                })
                .wrap(Wrap { trim: false })
                .style(Style::default().fg(theme::ATTENTION)),
                body,
            );
        } else if filtered.is_empty() {
            frame.render_widget(
                Paragraph::new(if self.models.is_empty() {
                    local!(
                        self.language,
                        "接続先のモデル一覧は空です",
                        "The connection has no models"
                    )
                } else {
                    local!(
                        self.language,
                        "一致するモデルがありません",
                        "No models match"
                    )
                }),
                body,
            );
        } else {
            let items = filtered
                .iter()
                .map(|model| {
                    let label = match (self.language, self.current.as_ref() == Some(*model)) {
                        (UiLanguage::En, true) => crate::ui::text_width::glyphs::formatted!(
                            "{model}  ● Current",
                            "{model}  * Current"
                        ),
                        (UiLanguage::Ja, true) => crate::ui::text_width::glyphs::formatted!(
                            "{model}  ● 現在",
                            "{model}  * 現在"
                        ),
                        (_, false) => (*model).clone(),
                    };
                    popup::item(&label, body.width)
                })
                .collect();
            popup::list(frame, body, items, self.selected);
        }
    }
}
impl UiState {
    pub(super) fn open_models(&mut self, argument: &str) -> Vec<UiAction<ClientOperation>> {
        self.refresh_connection_defaults();
        let name = if argument.is_empty() {
            self.view().connection.as_deref()
        } else {
            Some(argument)
        };
        let Some(connection) = crate::tui_host::configured_connection(&self.config, name) else {
            let message = local!(
                crate::tui_host::language(&self.config),
                "/models [connection] に設定済みの接続名を指定してください",
                "Specify a configured connection name with /models [connection]"
            );
            return self.command_error(message);
        };
        self.next_model_request = self.next_model_request.wrapping_add(1);
        self.models = Some(ModelPicker {
            language: crate::tui_host::language(&self.config),
            paint: Default::default(),
            filtered_indices: Vec::new(),
            request: self.next_model_request,
            current: (self.view().connection.as_ref() == Some(&connection))
                .then(|| self.view().model.clone())
                .flatten(),
            connection: connection.clone(),
            models: vec![],
            query: String::new(),
            selected: 0,
            loading: true,
            error: None,
            captured_at: None,
            last_attempt_at: None,
            notice_scroll: None,
        });
        vec![UiAction::LoadModels {
            connection,
            request_id: self.next_model_request,
        }]
    }
    pub(super) fn models_key(&mut self, key: KeyEvent) -> Vec<UiAction<ClientOperation>> {
        let Some(picker) = self.models.as_mut() else {
            return vec![];
        };
        match picker.key(key, popup::viewport(self.viewport)) {
            Outcome::None => vec![],
            Outcome::Close => {
                self.models = None;
                vec![]
            }
            Outcome::Reload(connection) => {
                self.next_model_request = self.next_model_request.wrapping_add(1);
                let picker = self.models.as_mut().expect("model picker is open");
                picker.request = self.next_model_request;
                picker.loading = true;
                picker.paint.set(None);
                vec![UiAction::LoadModels {
                    connection,
                    request_id: self.next_model_request,
                }]
            }
            Outcome::Copy(text) => vec![UiAction::CopyText {
                text,
                scope: shellboy_tui::ui_diagnostics::CopyScope::Value,
            }],
            Outcome::Select { connection, model } => {
                self.models = None;
                self.change_model(connection, model)
            }
        }
    }
    pub(super) fn change_model(
        &mut self,
        connection: String,
        model: String,
    ) -> Vec<UiAction<ClientOperation>> {
        if let Some(thread_id) = self.view().thread_id.clone() {
            vec![UiAction::Command(Command::ThreadSet(Box::new(
                ThreadSetArgs {
                    thread_id: Some(thread_id),
                    connection: Some(connection),
                    model: Some(model),
                    ..Default::default()
                },
            )))]
        } else {
            let view = self.active_view_mut();
            view.connection = Some(connection);
            view.model = Some(model);
            view.explicit_model = true;
            vec![]
        }
    }
}

#[cfg(test)]
mod wheel_tests {
    use super::*;
    #[test]
    fn failed_refresh_retains_facts_and_ignores_late_or_duplicate_results() {
        let mut picker = ModelPicker {
            language: UiLanguage::Ja,
            paint: Default::default(),
            filtered_indices: vec![],
            request: 1,
            connection: "mock".into(),
            current: None,
            models: vec![],
            query: String::new(),
            selected: 0,
            loading: true,
            error: None,
            captured_at: None,
            last_attempt_at: None,
            notice_scroll: None,
        };
        picker.accept(1, chrono::Utc::now(), Ok(vec!["saved-model".into()]));
        let captured = picker.captured_at;
        picker.request = 2;
        picker.loading = true;
        picker.accept(1, chrono::Utc::now(), Ok(vec!["late-model".into()]));
        assert!(picker.loading);
        assert_eq!(picker.models, ["saved-model"]);
        picker.accept(2, chrono::Utc::now(), Err("offline".into()));
        assert_eq!(picker.models, ["saved-model"]);
        assert_eq!(picker.captured_at, captured);
        assert!(picker.last_attempt_at >= captured);
        assert!(matches!(
            picker.key(
                KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
                Rect::new(0, 0, 80, 24)
            ),
            Outcome::None
        ));
        picker.accept(2, chrono::Utc::now(), Ok(vec!["duplicate".into()]));
        assert_eq!(picker.models, ["saved-model"]);
        assert_eq!(picker.error.as_deref(), Some("offline"));
        let mut terminal =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 24)).unwrap();
        terminal
            .draw(|frame| picker.draw(frame, frame.area()))
            .unwrap();
        let buffer = terminal.backend().buffer();
        let screen: String = (0..24)
            .map(|y| {
                let mut line = String::new();
                let mut x = 0;
                while x < 80 {
                    let symbol = buffer[(x, y)].symbol();
                    line.push_str(symbol);
                    x += unicode_width::UnicodeWidthStr::width(symbol).max(1) as u16;
                }
                line
            })
            .collect();
        assert!(screen.contains("saved-model"));
        assert!(screen.contains("再取得に失敗"));
        assert!(screen.contains("取得 UTC"));
    }

    #[test]
    fn prepared_model_filter_and_wheel_never_select_or_reload_a_model() {
        let mut picker = ModelPicker {
            language: UiLanguage::Ja,
            paint: Default::default(),
            filtered_indices: vec![],
            request: 1,
            connection: "mock".into(),
            current: None,
            models: vec![],
            query: String::new(),
            selected: 0,
            loading: true,
            error: None,
            captured_at: None,
            last_attempt_at: None,
            notice_scroll: None,
        };
        picker.accept(
            1,
            chrono::Utc::now(),
            Ok((0..30).map(|n| format!("model-{n:02}")).collect()),
        );
        let mut terminal =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 24)).unwrap();
        terminal
            .draw(|frame| picker.draw(frame, frame.area()))
            .unwrap();
        assert!(picker.paint_bounds().is_some());
        assert!(picker.wheel(3));
        assert_eq!(picker.filtered()[picker.selected], "model-03");
        assert!(picker.wheel(-100));
        assert!(!picker.wheel(-3));
        assert_eq!(picker.selected, 0);
        picker.paste("model-2");
        assert_eq!(picker.filtered_indices.len(), 10);
        assert!(picker.wheel(3));
        assert_eq!(picker.filtered()[picker.selected], "model-23");
        picker.request = 2;
        picker.loading = true;
        picker.accept(2, chrono::Utc::now(), Ok(vec!["other".into()]));
        assert!(picker.filtered_indices.is_empty());
        assert!(picker.paint_bounds().is_none());
        assert!(!picker.wheel(3));
    }
}

#[cfg(test)]
mod language_rendering_tests {
    use super::*;
    use shellboy_protocol::startup::UiLanguage;

    #[tokio::test]
    async fn live_connections_tui_reads_the_registry_without_recreating_its_state() {
        let mut config = crate::config::Config::parse("default_connection='old'\ndefault_model='synthetic'\n[connections.old]\nbase_url='http://127.0.0.1:1/v1'\n").unwrap();
        let clients = config.live_connections.clients(&config);
        let mut ui = UiState::new(&config, std::env::temp_dir());
        config.connections.clear();
        config.connections.insert(
            "new".into(),
            crate::config::Connection {
                base_url: "http://127.0.0.1:2/v1".into(),
                ..Default::default()
            },
        );
        config.default_connection = Some("new".into());
        config.connections.get_mut("new").unwrap().default_effort = Some("high".into());
        clients.adopt(&config);
        ui.open_models("");
        assert_eq!(ui.models.as_ref().unwrap().connection, "new");
        assert_eq!(ui.view().connection.as_deref(), Some("new"));
        assert_eq!(ui.view().effort.as_deref(), Some("high"));
        ui.models = None;
        ui.open_models("old");
        assert!(ui.models.is_none());
        // A fresh tab resolves the new default, without reconstructing UiState.
        let view = crate::ui::new_thread_view(&ui.config, std::env::temp_dir());
        assert_eq!(view.connection.as_deref(), Some("new"));
        ui.change_model("new".into(), "chosen".into());
        config.default_model = Some("later-default".into());
        clients.adopt(&config);
        ui.refresh_connection_defaults();
        assert_eq!(ui.view().model.as_deref(), Some("chosen"));
        ui.view_mut().explicit_model = false;
        ui.view_mut().explicit_effort = true;
        ui.view_mut().effort = Some("low".into());
        ui.refresh_connection_defaults();
        assert_eq!(ui.view().model.as_deref(), Some("later-default"));
        assert_eq!(ui.view().effort.as_deref(), Some("low"));
    }

    #[tokio::test]
    async fn live_connections_tui_model_command_and_context_warning_follow_add_change_remove() {
        let mut config = crate::config::Config::parse("default_connection='old'\ndefault_model='synthetic'\n[connections.old]\nbase_url='http://127.0.0.1:1/v1'\nauto_at_tokens=100\n").unwrap();
        let clients = config.live_connections.clients(&config);
        let mut ui = UiState::new(&config, std::env::temp_dir());
        config.connections.insert(
            "added".into(),
            crate::config::Connection {
                base_url: "http://127.0.0.1:2/v1".into(),
                auto_at_tokens: Some(100),
                ..Default::default()
            },
        );
        clients.adopt(&config);
        ui.insert("/model added synthetic", false);
        assert!(
            ui.event(crossterm::event::Event::Key(
                crossterm::event::KeyEvent::new(
                    crossterm::event::KeyCode::Enter,
                    crossterm::event::KeyModifiers::NONE
                )
            ))
            .is_empty()
        );
        assert_eq!(ui.view().connection.as_deref(), Some("added"));
        ui.view_mut().thread_id = Some("synthetic-saved".into());
        ui.view_mut().context_usage.input_tokens = Some(90);
        assert!(ui.live_context_bar().unwrap().warn());
        config.connections.get_mut("added").unwrap().auto_at_tokens = Some(1000);
        clients.adopt(&config);
        let bar = ui.live_context_bar().unwrap();
        assert_eq!(bar.auto_at, 1000);
        assert!(!bar.warn());
        config.connections.remove("added");
        clients.adopt(&config);
        assert_ne!(ui.live_context_bar().unwrap().auto_at, 1000);
        ui.models = None;
        ui.open_models("added");
        assert!(ui.models.is_none());
        ui.insert("/model added synthetic", false);
        let action = ui.event(crossterm::event::Event::Key(
            crossterm::event::KeyEvent::new(
                crossterm::event::KeyCode::Enter,
                crossterm::event::KeyModifiers::NONE,
            ),
        ));
        assert!(action.is_empty());
    }

    #[test]
    fn current_marker_follows_width_without_rewriting_model_id() {
        use ratatui::{Terminal, backend::TestBackend};
        let raw = "provider/raw | · → id";
        for (policy, marker) in [(Some(1), "●"), (Some(2), "*"), (None, "*")] {
            crate::ui::text_width::set_terminal_width(policy);
            for language in [UiLanguage::En, UiLanguage::Ja] {
                for width in [80, 120] {
                    let picker = ModelPicker {
                        language,
                        paint: Default::default(),
                        filtered_indices: vec![0],
                        request: 1,
                        connection: "mock".into(),
                        current: Some(raw.into()),
                        models: vec![raw.into()],
                        query: String::new(),
                        selected: 0,
                        loading: false,
                        error: None,
                        captured_at: Some(
                            chrono::DateTime::from_timestamp(1_700_000_000, 0).unwrap(),
                        ),
                        last_attempt_at: None,
                        notice_scroll: None,
                    };
                    let mut terminal = Terminal::new(TestBackend::new(width, 20)).unwrap();
                    terminal
                        .draw(|frame| picker.draw(frame, frame.area()))
                        .unwrap();
                    let buffer = terminal.backend().buffer();
                    let shown = (0..20)
                        .map(|y| {
                            (0..width)
                                .map(|x| buffer[(x, y)].symbol())
                                .collect::<String>()
                        })
                        .collect::<Vec<_>>()
                        .join("\n");
                    assert!(shown.contains(raw), "{policy:?} {language:?}: {shown}");
                    assert!(shown.contains(marker), "{policy:?} {language:?}: {shown}");
                    assert_eq!(picker.current.as_deref(), Some(raw));
                    assert_eq!(picker.models[0], raw);
                }
            }
        }
        crate::ui::text_width::clear_terminal_width();
    }

    #[test]
    fn japanese_notices_keep_original_wording_for_all_states() {
        use shellboy_tui::observation_notice::{
            Freshness, NextAction, ObservationKind, ObservationNotice,
        };
        let picker = ModelPicker {
            language: UiLanguage::Ja,
            paint: Default::default(),
            filtered_indices: vec![],
            request: 1,
            connection: "mock".into(),
            current: None,
            models: vec![],
            query: String::new(),
            selected: 0,
            loading: false,
            error: None,
            captured_at: None,
            last_attempt_at: None,
            notice_scroll: None,
        };
        for width in [Some(1), Some(2), None] {
            crate::ui::text_width::set_terminal_width(width);
            for freshness in [
                Freshness::Captured,
                Freshness::Stale,
                Freshness::FailedRefresh,
                Freshness::Unavailable,
            ] {
                let notice = ObservationNotice {
                    kind: ObservationKind::Models,
                    captured_at: Some(chrono::DateTime::from_timestamp(1_700_000_000, 0).unwrap()),
                    last_attempt_at: Some(
                        chrono::DateTime::from_timestamp(1_700_000_001, 0).unwrap(),
                    ),
                    freshness,
                    next_action: NextAction::RefreshModels,
                    confirmation_enabled: false,
                };
                assert_eq!(
                    picker.notice_text(&notice),
                    crate::ui::text_width::glyphs::decorate(&notice.text())
                );
            }
        }
        crate::ui::text_width::set_terminal_width(None);
    }

    #[test]
    fn model_error_is_bilingual_without_rewriting_provider_text() {
        fn configure(ui: &mut UiState) {
            ui.models = Some(ModelPicker {
                language: ui.config.ui.language,
                paint: Default::default(),
                filtered_indices: vec![],
                request: 1,
                connection: "mock".into(),
                current: None,
                models: vec![],
                query: String::new(),
                selected: 0,
                loading: false,
                error: Some("PROVIDER-ERROR: opaque detail".into()),
                captured_at: None,
                last_attempt_at: None,
                notice_scroll: None,
            });
        }
        fn expected(language: UiLanguage) -> &'static [&'static str] {
            match language {
                UiLanguage::En => &["Could not retrieve", "PROVIDER-ERROR: opaque detail"],
                UiLanguage::Ja => &["取得できません", "PROVIDER-ERROR: opaque detail"],
            }
        }
        super::super::i18n::verify_screen(configure, expected);
    }

    #[test]
    fn narrow_model_picker_keeps_count_and_primary_actions_visible() {
        use crate::ui::text_width::UnicodeWidthStr;
        use ratatui::{Terminal, backend::TestBackend};
        for observed in [Some(1), Some(2), None] {
            crate::ui::text_width::set_terminal_width(observed);
            for language in [UiLanguage::En, UiLanguage::Ja] {
                let picker = ModelPicker {
                    language,
                    paint: Default::default(),
                    filtered_indices: vec![0, 1],
                    request: 1,
                    connection: "proxy".into(),
                    current: None,
                    models: vec!["model-a".into(), "model-b".into()],
                    query: String::new(),
                    selected: 1,
                    loading: false,
                    error: None,
                    captured_at: Some(chrono::DateTime::from_timestamp(1_700_000_000, 0).unwrap()),
                    last_attempt_at: None,
                    notice_scroll: None,
                };
                let mut terminal = Terminal::new(TestBackend::new(35, 18)).unwrap();
                terminal
                    .draw(|frame| picker.draw(frame, frame.area()))
                    .unwrap();
                let buffer = terminal.backend().buffer();
                let mut screen = String::new();
                for y in 0..18 {
                    let mut x = 0;
                    while x < 35 {
                        let symbol = buffer[(x, y)].symbol();
                        screen.push_str(symbol);
                        x += symbol.width().max(1) as u16;
                    }
                    screen.push('\n');
                }
                let (count, back, select) = match language {
                    UiLanguage::En => ("2 / 2 models", "Esc Back", "Enter Change"),
                    UiLanguage::Ja => ("2 / 2件", "Esc 戻る", "Enter 変更"),
                };
                for phrase in [count, back, select] {
                    assert!(
                        screen.contains(phrase),
                        "{observed:?} {language:?}: missing {phrase:?}: {screen}"
                    );
                }
            }
        }
        crate::ui::text_width::clear_terminal_width();
    }

    #[test]
    fn multiple_model_count_is_bilingual_at_standard_widths() {
        fn configure(ui: &mut UiState) {
            ui.models = Some(ModelPicker {
                language: ui.config.ui.language,
                paint: Default::default(),
                filtered_indices: vec![0, 1],
                request: 1,
                connection: "mock".into(),
                current: None,
                models: vec!["model-one".into(), "model-two".into()],
                query: String::new(),
                selected: 0,
                loading: false,
                error: None,
                captured_at: Some(chrono::DateTime::from_timestamp(1_700_000_000, 0).unwrap()),
                last_attempt_at: None,
                notice_scroll: None,
            });
        }
        fn expected(language: UiLanguage) -> &'static [&'static str] {
            match language {
                UiLanguage::En => &["1 / 2 models", "model-one"],
                UiLanguage::Ja => &["1 / 2件", "model-one"],
            }
        }
        super::super::i18n::verify_screen(configure, expected);
    }

    #[test]
    fn single_model_count_is_bilingual_at_standard_widths() {
        fn configure(ui: &mut UiState) {
            ui.models = Some(ModelPicker {
                language: ui.config.ui.language,
                paint: Default::default(),
                filtered_indices: vec![0],
                request: 1,
                connection: "mock".into(),
                current: None,
                models: vec!["fixture-model".into()],
                query: String::new(),
                selected: 0,
                loading: false,
                error: None,
                captured_at: Some(chrono::DateTime::from_timestamp(1_700_000_000, 0).unwrap()),
                last_attempt_at: None,
                notice_scroll: None,
            });
        }
        fn expected(language: UiLanguage) -> &'static [&'static str] {
            match language {
                UiLanguage::En => &["1 / 1 model", "fixture-model"],
                UiLanguage::Ja => &["1 / 1件", "fixture-model"],
            }
        }
        super::super::i18n::verify_screen(configure, expected);
    }

    #[test]
    fn loading_model_picker_is_bilingual_at_standard_widths() {
        fn configure(ui: &mut UiState) {
            ui.models = Some(ModelPicker {
                language: ui.config.ui.language,
                paint: Default::default(),
                filtered_indices: vec![],
                request: 1,
                connection: "mock".into(),
                current: None,
                models: vec![],
                query: String::new(),
                selected: 0,
                loading: true,
                error: None,
                captured_at: None,
                last_attempt_at: None,
                notice_scroll: None,
            });
        }
        fn expected(language: UiLanguage) -> &'static [&'static str] {
            match language {
                UiLanguage::En => &["0 / 0 models", "Loading models", "Ctrl+R"],
                UiLanguage::Ja => &["0 / 0件", "モデル一覧を取得中", "Ctrl+R"],
            }
        }
        super::super::i18n::verify_screen(configure, expected);
    }
}
