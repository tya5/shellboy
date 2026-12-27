//! Presentation and draft values for a Core-admitted typed ask.
use serde_json::{Map, Value};

pub(super) struct TypedAsk {
    pub title: Option<String>,
    pub description: Option<String>,
    pub fields: Vec<Field>,
}

pub(super) struct Field {
    key: String,
    pub label: String,
    pub description: Option<String>,
    pub required: bool,
    pub kind: Kind,
    pub draft: Option<Value>,
    edited: bool,
    overlap: Option<Overlap>,
}

pub(super) enum Kind {
    String {
        min: Option<u64>,
        max: Option<u64>,
        format: Option<String>,
    },
    Number {
        integer: bool,
        min: Option<serde_json::Number>,
        max: Option<serde_json::Number>,
    },
    Boolean,
    Choice(Vec<Choice>),
    Multiple {
        choices: Vec<Choice>,
        min: Option<u64>,
        max: Option<u64>,
    },
}

pub(super) struct Choice {
    pub title: String,
    value: String,
}

impl TypedAsk {
    // Read the supported presentation shape, not the owner's admission rules.
    pub(super) fn from_schema(schema: &Value) -> Option<Self> {
        let text = |key: &str| schema[key].as_str().map(str::to_owned);
        let fields = schema["properties"]
            .as_object()?
            .iter()
            .map(|(key, value)| {
                Field::new(
                    key,
                    value,
                    schema["required"].as_array().is_some_and(|required| {
                        required.iter().any(|name| name.as_str() == Some(key))
                    }),
                )
            })
            .collect::<Option<_>>()?;
        Some(Self {
            title: text("title"),
            description: text("description"),
            fields,
        })
    }

    fn answer(
        &self,
        offset: impl Fn(&NaiveDateTime) -> LocalResult<FixedOffset>,
    ) -> Result<Map<String, Value>, (usize, InputError)> {
        let mut answer = Map::new();
        for (index, field) in self.fields.iter().enumerate() {
            if let Some(value) = field.value(&offset).map_err(|error| (index, error))? {
                answer.insert(field.key.clone(), value);
            }
        }
        Ok(answer)
    }
}

impl Field {
    fn new(key: &str, schema: &Value, required: bool) -> Option<Self> {
        let text = |key: &str| schema[key].as_str().map(str::to_owned);
        let count = |key: &str| schema[key].as_u64();
        let number = |key: &str| schema[key].as_number().cloned();
        let kind = match schema["type"].as_str()? {
            "string" if schema.get("oneOf").is_some() => Kind::Choice(choices(&schema["oneOf"])?),
            "string" => Kind::String {
                min: count("minLength"),
                max: count("maxLength"),
                format: text("format"),
            },
            "number" | "integer" => Kind::Number {
                integer: schema["type"] == "integer",
                min: number("minimum"),
                max: number("maximum"),
            },
            "boolean" => Kind::Boolean,
            "array" => Kind::Multiple {
                choices: choices(&schema["items"]["anyOf"])?,
                min: count("minItems"),
                max: count("maxItems"),
            },
            _ => return None,
        };
        Some(Self {
            key: key.to_owned(),
            label: text("title").unwrap_or_else(|| key.to_owned()),
            description: text("description"),
            required,
            kind,
            draft: schema.get("default").cloned(),
            edited: false,
            overlap: None,
        })
    }

    fn value(
        &self,
        offset: impl Fn(&NaiveDateTime) -> LocalResult<FixedOffset>,
    ) -> Result<Option<Value>, InputError> {
        let Some(draft) = &self.draft else {
            return Ok(None);
        };
        let value = match (&self.kind, draft) {
            (Kind::Number { .. }, Value::String(text)) => {
                Value::Number(text.parse().map_err(|_| InputError::Number)?)
            }
            (Kind::String { format, .. }, Value::String(text))
                if self.edited && format.as_deref() == Some("date-time") =>
            {
                let local = ["%Y-%m-%dT%H:%M:%S%.f", "%Y-%m-%dT%H:%M"]
                    .into_iter()
                    .find_map(|pattern| NaiveDateTime::parse_from_str(text, pattern).ok());
                let Some(local) = local else {
                    return Ok(Some(draft.clone()));
                };
                let offset = match offset(&local) {
                    LocalResult::None => return Err(InputError::NonexistentLocalTime),
                    LocalResult::Single(offset) => offset,
                    LocalResult::Ambiguous(first, second) => self
                        .overlap
                        .as_ref()
                        .and_then(|overlap| overlap.selected)
                        .filter(|selected| *selected == first || *selected == second)
                        .ok_or(InputError::Overlap([first, second]))?,
                };
                let time = local
                    .and_local_timezone(offset)
                    .single()
                    .filter(|_| offset.local_minus_utc() % 60 == 0)
                    .ok_or(InputError::UnrepresentableOffset)?;
                Value::String(time.to_rfc3339_opts(SecondsFormat::AutoSi, true))
            }
            _ => draft.clone(),
        };
        Ok(Some(value))
    }

    pub(super) fn select(&mut self, index: usize) {
        match &self.kind {
            Kind::Choice(choices) => {
                if let Some(choice) = choices.get(index) {
                    self.draft = Some(Value::String(choice.value.clone()));
                }
            }
            Kind::Multiple { choices, .. } => {
                if let Some(choice) = choices.get(index) {
                    let value = Value::String(choice.value.clone());
                    let selected = self.draft.get_or_insert_with(|| Value::Array(Vec::new()));
                    if let Some(selected) = selected.as_array_mut() {
                        if let Some(index) = selected.iter().position(|item| item == &value) {
                            selected.remove(index);
                        } else {
                            selected.push(value);
                        }
                    }
                }
            }
            _ => {}
        }
    }

    pub(super) fn selected(&self, index: usize) -> bool {
        match (&self.kind, &self.draft) {
            (Kind::Choice(choices), Some(Value::String(value))) => choices
                .get(index)
                .is_some_and(|choice| &choice.value == value),
            (Kind::Multiple { choices, .. }, Some(Value::Array(values))) => {
                choices.get(index).is_some_and(|choice| {
                    values
                        .iter()
                        .any(|value| value.as_str() == Some(choice.value.as_str()))
                })
            }
            _ => false,
        }
    }
}

fn choices(schema: &Value) -> Option<Vec<Choice>> {
    schema
        .as_array()?
        .iter()
        .map(|choice| {
            Some(Choice {
                title: choice["title"].as_str()?.to_owned(),
                value: choice["const"].as_str()?.to_owned(),
            })
        })
        .collect()
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn typed_ask_projects_labels_and_emits_choice_values_without_validating_constraints() {
        let mut ask = TypedAsk::from_schema(&json!({
            "type": "object", "title": "Configure", "description": "Choose preferences",
            "required": ["tier", "tags", "account"], "properties": {
                "tier": {"type": "string", "oneOf": [{"const": "p", "title": "Premium"}]},
                "tags": {"type": "array", "minItems": 1, "maxItems": 2, "items": {"anyOf": [{"const": "n", "title": "News"}]}},
                "alerts": {"type": "boolean", "default": false},
                "account": {"type": "string", "title": "Email", "description": "Work address", "format": "email", "minLength": 4, "maxLength": 32},
                "count": {"type": "integer", "minimum": 1, "maximum": 5}
            }
        })).unwrap();
        assert_eq!(ask.title.as_deref(), Some("Configure"));
        assert_eq!(ask.description.as_deref(), Some("Choose preferences"));
        for field in &mut ask.fields {
            match &field.kind {
                Kind::Choice(choices) => {
                    assert_eq!(choices[0].title, "Premium");
                    field.select(0);
                    assert!(field.selected(0));
                }
                Kind::Multiple { min, max, .. } => {
                    assert_eq!((*min, *max), (Some(1), Some(2)));
                    field.select(0);
                    assert!(field.selected(0));
                    field.select(0);
                    assert!(!field.selected(0));
                }
                Kind::String { min, max, format } => {
                    assert_eq!(
                        (*min, *max, format.as_deref()),
                        (Some(4), Some(32), Some("email"))
                    );
                    assert_eq!(field.label, "Email");
                    assert_eq!(field.description.as_deref(), Some("Work address"));
                    assert!(field.required);
                }
                Kind::Number { integer, min, max } => {
                    assert!(*integer);
                    assert_eq!(min.as_ref().and_then(serde_json::Number::as_i64), Some(1));
                    assert_eq!(max.as_ref().and_then(serde_json::Number::as_i64), Some(5));
                    field.draft = Some(json!(9));
                }
                Kind::Boolean => {}
            }
        }
        assert_eq!(
            Value::Object(ask.answer(|_| unreachable!()).ok().unwrap()),
            json!({"tier":"p", "tags":[], "alerts":false, "count":9})
        );
    }
}

use super::{UiState, i18n::local, popup};
use crate::{host::Host, queue_model::ReplyTarget, ui_action::UiAction};
use chrono::{FixedOffset, Local, LocalResult, NaiveDateTime, SecondsFormat, TimeZone};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::{Frame, layout::Rect};
use shellboy_protocol::command_args::TypedMessageReply;
use shellboy_protocol::startup::UiLanguage;

#[derive(Clone, Copy)]
enum Row {
    Field(usize),
    Choice(usize, usize),
    Accept,
    Decline,
}

pub(super) enum FormAction {
    Close,
    Accept(Map<String, Value>),
    Decline,
    None,
}

#[derive(Clone, Copy)]
enum InputError {
    Number,
    NonexistentLocalTime,
    Overlap([FixedOffset; 2]),
    UnrepresentableOffset,
}

struct Overlap {
    offsets: [FixedOffset; 2],
    selected: Option<FixedOffset>,
}

#[derive(Clone, Copy)]
enum Detail {
    Field,
    Receipt,
}

enum Session {
    Reading(Box<Question>),
    Editing {
        inspect: bool,
    },
    Submitting {
        request: uuid::Uuid,
        unread: Option<Box<Question>>,
    },
    Recovery {
        receipt: String,
        detail: Option<Detail>,
    },
}

pub(super) struct Form {
    pub message_id: String,
    session: Session,
    ask: TypedAsk,
    selected: usize,
    input_error: Option<(usize, InputError)>,
    owner_error: Option<(Option<usize>, String)>,
    reader: popup::Reader,
    scroll: u16,
}

impl Form {
    pub(super) fn new(message_id: String, schema: &Value) -> Option<Self> {
        Some(Self {
            message_id,
            session: Session::Editing { inspect: false },
            ask: TypedAsk::from_schema(schema)?,
            selected: 0,
            input_error: None,
            owner_error: None,
            reader: popup::Reader::default(),
            scroll: 0,
        })
    }

    fn rows(&self) -> Vec<Row> {
        let mut rows = Vec::new();
        for (index, field) in self.ask.fields.iter().enumerate() {
            rows.push(Row::Field(index));
            let choices = match &field.kind {
                Kind::Choice(choices) | Kind::Multiple { choices, .. } => choices.len(),
                _ => 0,
            };
            rows.extend((0..choices).map(|choice| Row::Choice(index, choice)));
        }
        if matches!(self.session, Session::Editing { .. }) {
            rows.extend([Row::Accept, Row::Decline]);
        }
        rows
    }

    pub(super) fn edit_text(&mut self, text: &str) {
        if !matches!(self.session, Session::Editing { inspect: false }) {
            return;
        }
        let Some(Row::Field(index)) = self.rows().get(self.selected).copied() else {
            return;
        };
        let field = &mut self.ask.fields[index];
        if matches!(field.kind, Kind::String { .. } | Kind::Number { .. }) {
            let mut value = field.draft.take().map_or_else(String::new, input_text);
            value.extend(text.chars().filter(|ch| !ch.is_control()));
            field.draft = Some(Value::String(value));
            field.edited = true;
            field.overlap = None;
            self.input_error = None;
        }
    }

    pub(super) fn key(&mut self, key: KeyEvent) -> FormAction {
        let rows = self.rows();
        let row = rows[self.selected];
        match key.code {
            KeyCode::Esc => return FormAction::Close,
            KeyCode::Down | KeyCode::Tab => {
                self.selected = popup::move_selection(self.selected, 1, rows.len())
            }
            KeyCode::Up | KeyCode::BackTab => {
                self.selected = popup::move_selection(self.selected, -1, rows.len())
            }
            KeyCode::Enter => match row {
                Row::Accept => {
                    return self.accept(|time| Local.offset_from_local_datetime(time));
                }
                Row::Decline => return FormAction::Decline,
                Row::Choice(index, choice) => self.ask.fields[index].select(choice),
                Row::Field(index) => {
                    let field = &mut self.ask.fields[index];
                    if matches!(field.kind, Kind::Boolean) {
                        field.draft = Some(Value::Bool(
                            !field
                                .draft
                                .as_ref()
                                .and_then(Value::as_bool)
                                .unwrap_or(false),
                        ));
                    } else if matches!(field.kind, Kind::String { .. }) && field.draft.is_none() {
                        field.draft = Some(Value::String(String::new()));
                        field.edited = true;
                    }
                }
            },
            KeyCode::Char(' ') if matches!(row, Row::Choice(..)) => {
                if let Row::Choice(index, choice) = row {
                    self.ask.fields[index].select(choice);
                }
            }
            KeyCode::Left | KeyCode::Right => {
                if let Row::Field(index) = row
                    && let Some(overlap) = &mut self.ask.fields[index].overlap
                {
                    overlap.selected =
                        Some(overlap.offsets[usize::from(key.code == KeyCode::Right)]);
                    self.input_error = None;
                }
            }
            KeyCode::Delete => {
                if let Row::Field(index) | Row::Choice(index, _) = row {
                    self.ask.fields[index].draft = None;
                    self.ask.fields[index].overlap = None;
                    self.input_error = None;
                }
            }
            KeyCode::Backspace => {
                if let Row::Field(index) = row {
                    let field = &mut self.ask.fields[index];
                    if matches!(field.kind, Kind::String { .. } | Kind::Number { .. })
                        && let Some(draft) = field.draft.take()
                    {
                        let mut text = input_text(draft);
                        text.pop();
                        field.draft =
                            if text.is_empty() && matches!(field.kind, Kind::Number { .. }) {
                                None
                            } else {
                                Some(Value::String(text))
                            };
                        field.edited = true;
                        field.overlap = None;
                        self.input_error = None;
                    }
                }
            }
            KeyCode::Char(ch)
                if !key.modifiers.intersects(
                    KeyModifiers::ALT | KeyModifiers::CONTROL | KeyModifiers::SUPER,
                ) =>
            {
                self.edit_text(ch.encode_utf8(&mut [0; 4]));
            }
            _ => {}
        }
        FormAction::None
    }

    fn accept(
        &mut self,
        offset: impl Fn(&NaiveDateTime) -> LocalResult<FixedOffset>,
    ) -> FormAction {
        match self.encode_with_offset(offset) {
            Ok(answer) => FormAction::Accept(answer),
            Err((index, error)) => {
                self.focus_field(index);
                self.input_error = Some((index, error));
                if let InputError::Overlap(offsets) = error {
                    self.ask.fields[index].overlap = Some(Overlap {
                        offsets,
                        selected: None,
                    });
                }
                FormAction::None
            }
        }
    }

    fn focus_field(&mut self, index: usize) {
        self.selected = self
            .rows()
            .iter()
            .position(|row| matches!(row, Row::Field(field) if *field == index))
            .expect("field row");
    }

    fn encode_with_offset(
        &self,
        offset: impl Fn(&NaiveDateTime) -> LocalResult<FixedOffset>,
    ) -> Result<Map<String, Value>, (usize, InputError)> {
        self.ask.answer(offset)
    }

    fn show_owner_error(&mut self, pointer: &str, keyword: &str) {
        let field = pointer.strip_prefix('/').and_then(|tail| {
            let head = tail.split_once('/').map_or(tail, |(head, _)| head);
            self.ask
                .fields
                .iter()
                .position(|field| field.key.replace('~', "~0").replace('/', "~1") == head)
        });
        if let Some(index) = field {
            self.focus_field(index);
        }
        self.owner_error = Some((field, format!("{}: {}", plain(pointer), plain(keyword))));
    }

    pub(super) fn draw(
        &mut self,
        frame: &mut Frame<'_>,
        area: Rect,
        language: UiLanguage,
        budget: usize,
    ) {
        let detail = match &mut self.session {
            Session::Reading(question) => {
                let refusal = self
                    .owner_error
                    .as_ref()
                    .map(|(_, message)| message.as_str());
                question.draw(frame, area, language, budget, false, refusal);
                return;
            }
            Session::Submitting {
                unread: Some(question),
                ..
            } => {
                question.draw(frame, area, language, budget, true, None);
                return;
            }
            Session::Editing { inspect: true } => Some(Detail::Field),
            Session::Recovery { detail, .. } => *detail,
            _ => None,
        };
        if let Some(detail) = detail {
            let (title, text) = match detail {
                Detail::Receipt => {
                    let Session::Recovery { receipt, .. } = &self.session else {
                        unreachable!()
                    };
                    (
                        local!(
                            language,
                            "返信の結果を確認できません",
                            "Reply outcome unconfirmed"
                        ),
                        receipt.clone(),
                    )
                }
                Detail::Field => {
                    let row = self.rows()[self.selected];
                    let text = self.row_text(row, language);
                    let text = match row {
                        Row::Choice(index, _) => {
                            format!("{}\n{text}", self.row_text(Row::Field(index), language))
                        }
                        _ => text,
                    };
                    (
                        local!(language, "入力項目の詳細", "Focused entry details"),
                        text,
                    )
                }
            };
            let footer = local!(
                language,
                "Up/Down 移動 | Esc 戻る",
                "Up/Down Scroll | Esc Back"
            );
            let body = popup::panel(frame, area, title, "", footer);
            self.scroll = self
                .reader
                .render_text(budget, frame, body, self.scroll, &text);
            return;
        }
        let title =
            self.ask
                .title
                .as_deref()
                .unwrap_or(local!(language, "回答フォーム", "Reply form"));
        let description = self
            .ask
            .description
            .as_deref()
            .map(plain)
            .unwrap_or_default();
        let context = match self.owner_error.as_ref() {
            Some((None, error)) => error,
            _ => &description,
        };
        let footer = if matches!(self.session, Session::Submitting { .. }) {
            local!(language, "回答を送信中", "Submitting reply")
        } else if matches!(self.session, Session::Recovery { .. }) {
            local!(
                language,
                "返信結果は未確認 | F6 エラー詳細 | F4 項目詳細 | Esc 戻る",
                "Reply outcome unconfirmed | F6 Error details | F4 Inspect | Esc Back"
            )
        } else {
            local!(
                language,
                "Up/Down 移動 | Enter 選択・実行\nDelete 未入力 | F3 質問 | F4 項目詳細 | Esc 戻る",
                "Up/Down Move | Enter Select/Submit\nDelete Unset | F3 Question | F4 Inspect | Esc Back"
            )
        };
        let body = popup::panel(frame, area, &plain(title), context, footer);
        let items = self
            .rows()
            .into_iter()
            .map(|row| popup::Item::new(self.row_text(row, language)))
            .collect();
        popup::list(frame, body, items, self.selected);
    }

    fn row_text(&self, row: Row, language: UiLanguage) -> String {
        match row {
            Row::Accept => local!(language, "回答を送信", "Send answer").into(),
            Row::Decline => local!(language, "回答を辞退", "Decline").into(),
            Row::Field(index) => {
                let field = &self.ask.fields[index];
                let mut lines = Vec::new();
                if let Some((Some(at), error)) = &self.owner_error
                    && *at == index
                {
                    lines.push(error.clone());
                }
                if let Some((at, error)) = self.input_error
                    && at == index
                {
                    let message = match error {
                        InputError::Number => {
                            local!(language, "数値を入力してください", "Enter a JSON number")
                        }
                        InputError::NonexistentLocalTime => local!(
                            language,
                            "この現地時刻は存在しません",
                            "This local time does not exist"
                        ),
                        InputError::Overlap(_) => local!(
                            language,
                            "Left/Right で時刻を選択",
                            "Choose an occurrence with Left/Right"
                        ),
                        InputError::UnrepresentableOffset => local!(
                            language,
                            "UTC オフセットを指定してください",
                            "Enter an explicit UTC offset"
                        ),
                    };
                    lines.push(message.into());
                }
                if let Some(overlap) = &field.overlap {
                    let [first, second] = overlap.offsets;
                    let mark = |offset| {
                        if overlap.selected == Some(offset) {
                            "(*)"
                        } else {
                            "( )"
                        }
                    };
                    lines.push(format!(
                        "{} UTC{first} | {} UTC{second}",
                        mark(first),
                        mark(second)
                    ));
                }
                lines.push(field.display(language));
                lines.join("\n")
            }
            Row::Choice(index, choice) => {
                let field = &self.ask.fields[index];
                match &field.kind {
                    Kind::Choice(choices) => format!(
                        "  {}. {} {}",
                        choice + 1,
                        if field.selected(choice) { "(*)" } else { "( )" },
                        plain(&choices[choice].title)
                    ),
                    Kind::Multiple { choices, .. } => format!(
                        "  {} {}",
                        if field.selected(choice) { "[x]" } else { "[ ]" },
                        plain(&choices[choice].title)
                    ),
                    _ => unreachable!(),
                }
            }
        }
    }

    fn reset_reader(&mut self) {
        self.reader.clear();
        self.scroll = 0;
    }

    fn question(&self) -> Option<&Question> {
        match &self.session {
            Session::Reading(question)
            | Session::Submitting {
                unread: Some(question),
                ..
            } => Some(question),
            _ => None,
        }
    }

    pub(super) fn reader_layout_bytes(&self) -> usize {
        self.reader.layout_bytes()
            + self
                .question()
                .map_or(0, |question| question.reader.layout_bytes())
    }

    pub(super) fn reader_body_bytes(&self) -> usize {
        self.question().map_or(0, |question| match &question.page {
            QuestionPage::Ready { text, .. } => text.capacity(),
            _ => 0,
        })
    }
}

fn plain(text: &str) -> String {
    shellboy_protocol::plain_text::sanitize_plain(text, 0).0
}

fn input_text(value: Value) -> String {
    match value {
        Value::String(text) => text,
        value => value.to_string(),
    }
}

impl Field {
    fn display(&self, language: UiLanguage) -> String {
        fn bounds<T: std::fmt::Display>(min: Option<T>, max: Option<T>) -> String {
            match (min, max) {
                (None, None) => String::new(),
                (Some(min), None) => format!(" >= {min}"),
                (None, Some(max)) => format!(" <= {max}"),
                (Some(min), Some(max)) => format!(" {min} .. {max}"),
            }
        }
        let hint = match &self.kind {
            Kind::String { min, max, format } => format!(
                "{}{}",
                format
                    .as_deref()
                    .unwrap_or(local!(language, "文字列", "Text")),
                bounds(*min, *max)
            ),
            Kind::Number { integer, min, max } => format!(
                "{}{}",
                if *integer {
                    local!(language, "整数", "Integer")
                } else {
                    local!(language, "数値", "Number")
                },
                bounds(min.as_ref(), max.as_ref())
            ),
            Kind::Boolean => local!(language, "はい／いいえ", "Yes/No").into(),
            Kind::Choice(_) => local!(language, "単一選択", "Choose one").into(),
            Kind::Multiple { min, max, .. } => format!(
                "{}{}",
                local!(language, "複数選択", "Choose multiple"),
                bounds(*min, *max)
            ),
        };
        let required = if self.required { " *" } else { "" };
        let mut line = format!("{}{required} ({hint})", plain(&self.label));
        if !matches!(self.kind, Kind::Choice(_) | Kind::Multiple { .. }) {
            let value = match &self.draft {
                Some(Value::Bool(true)) => local!(language, "はい", "Yes").to_owned(),
                Some(Value::Bool(false)) => local!(language, "いいえ", "No").to_owned(),
                Some(value) => plain(&value.to_string()),
                None => local!(language, "未入力", "Unset").to_owned(),
            };
            line.push_str(&format!(": {value}"));
        }
        if let Some(description) = &self.description {
            line.push('\n');
            line.push_str(&plain(description));
        }
        line
    }
}

struct Question {
    cursor: Option<String>,
    page: QuestionPage,
    reader: popup::Reader,
    scroll: u16,
}

enum QuestionPage {
    Loading(uuid::Uuid),
    Ready { text: String, next: Option<String> },
    Failed(String),
}

impl Question {
    fn draw(
        &mut self,
        frame: &mut Frame<'_>,
        area: Rect,
        language: UiLanguage,
        budget: usize,
        submitting: bool,
        refusal: Option<&str>,
    ) {
        let title = local!(language, "依頼の原文", "Original question");
        let (text, footer) = match &self.page {
            QuestionPage::Loading(_) => (
                local!(
                    language,
                    "原文を読み込んでいます",
                    "Loading the original question"
                ),
                local!(language, "Esc 戻る", "Esc Back"),
            ),
            QuestionPage::Failed(error) => (
                error.as_str(),
                local!(
                    language,
                    "R 再取得 | F5 辞退 | Esc 戻る",
                    "R Re-read | F5 Decline | Esc Back"
                ),
            ),
            QuestionPage::Ready { next, text } => (
                text.as_str(),
                if next.is_some() {
                    local!(
                        language,
                        "Up/Down 移動 | Enter 次のページ | Esc 戻る",
                        "Up/Down Scroll | Enter Next Page | Esc Back"
                    )
                } else {
                    local!(
                        language,
                        "Up/Down 移動 | Enter 回答フォーム | Esc 戻る",
                        "Up/Down Scroll | Enter Open Form | Esc Back"
                    )
                },
            ),
        };
        let footer = if submitting {
            local!(language, "回答を送信中", "Submitting reply")
        } else {
            footer
        };
        let body = popup::panel(frame, area, title, refusal.unwrap_or_default(), footer);
        self.scroll = self
            .reader
            .render_text(budget, frame, body, self.scroll, text);
    }
}

impl Form {
    fn read_question<C>(&mut self, cursor: Option<String>) -> UiAction<C> {
        let request_id = uuid::Uuid::new_v4();
        self.session = Session::Reading(Box::new(Question {
            cursor: cursor.clone(),
            page: QuestionPage::Loading(request_id),
            reader: popup::Reader::default(),
            scroll: 0,
        }));
        UiAction::ReadTypedQuestion {
            request_id,
            node_id: self.message_id.clone(),
            cursor,
        }
    }
}

pub(super) fn form_required(language: UiLanguage) -> &'static str {
    local!(
        language,
        "この依頼には回答フォームを使用してください",
        "Use the form to reply to this request"
    )
}

impl<H: Host> UiState<H> {
    pub(super) fn begin_reply(&mut self, target: ReplyTarget) -> Vec<UiAction<H::ClientOperation>> {
        if !target.is_for_human() {
            return vec![];
        }
        self.dirty = true;
        let language = H::language(&self.config);
        if !target.applied {
            self.active_view_mut().status = local!(
                language,
                "反映後に返信できます",
                "Reply after the message is applied"
            )
            .into();
        } else if let Some(schema) = &target.answer_schema {
            if let Some(mut form) = serde_json::from_str::<Value>(schema)
                .ok()
                .and_then(|schema| Form::new(target.message_id, &schema))
            {
                let action = form.read_question(None);
                self.typed_ask = Some(form);
                return vec![action];
            } else {
                self.active_view_mut().status = local!(
                    language,
                    "回答フォームを表示できません",
                    "Cannot display the reply form"
                )
                .into();
            }
        } else {
            let view = self.active_view_mut();
            view.composer.reply = Some(target);
            view.status = local!(
                language,
                "判断への返信を入力してください",
                "Enter your decision"
            )
            .into();
        }
        vec![]
    }

    pub(super) fn typed_question_page(
        &mut self,
        request_id: uuid::Uuid,
        result: Result<shellboy_protocol::history_reply::HistoryBody, H::Error>,
    ) {
        let Some(form) = &mut self.typed_ask else {
            return;
        };
        let Session::Reading(question) = &mut form.session else {
            return;
        };
        if !matches!(question.page, QuestionPage::Loading(id) if id == request_id) {
            return;
        }
        question.page = match result {
            Ok(body) if body.node_id == form.message_id && body.tombstone_reason.is_none() => {
                QuestionPage::Ready {
                    text: body.text,
                    next: body.next_cursor,
                }
            }
            Ok(_) => QuestionPage::Failed(
                local!(
                    H::language(&self.config),
                    "保存された依頼の原文を表示できません",
                    "The saved question is unavailable"
                )
                .into(),
            ),
            Err(error) => QuestionPage::Failed(H::error_message(&error).into()),
        };
        self.retention_pending |= matches!(question.page, QuestionPage::Ready { .. });
        self.dirty = true;
    }

    pub(super) fn typed_ask_key(&mut self, key: KeyEvent) -> Vec<UiAction<H::ClientOperation>> {
        let Some(form) = self.typed_ask.as_mut() else {
            return vec![];
        };
        if key.kind == crossterm::event::KeyEventKind::Release {
            return vec![];
        }
        let action = match &mut form.session {
            Session::Submitting { .. } => return vec![],
            Session::Reading(question) => {
                let bounds = question.reader.bounds();
                match (&question.page, key.code) {
                    (_, KeyCode::Esc) => FormAction::Close,
                    (QuestionPage::Failed(_), KeyCode::F(5))
                        if key.kind == crossterm::event::KeyEventKind::Press =>
                    {
                        FormAction::Decline
                    }
                    (QuestionPage::Failed(_), KeyCode::Char('r' | 'R')) => {
                        let cursor = question.cursor.clone();
                        return vec![form.read_question(cursor)];
                    }
                    (QuestionPage::Ready { next, .. }, KeyCode::Enter)
                        if key.kind == crossterm::event::KeyEventKind::Press
                            && bounds.visible > 0
                            && question.scroll == bounds.maximum =>
                    {
                        if let Some(cursor) = next.clone() {
                            return vec![form.read_question(Some(cursor))];
                        }
                        form.session = Session::Editing { inspect: false };
                        return vec![];
                    }
                    _ => {
                        if let Some(scroll) =
                            popup::reader_key(key.code, question.scroll, bounds.visible)
                        {
                            question.scroll = scroll.min(bounds.maximum);
                        }
                        return vec![];
                    }
                }
            }
            Session::Editing { inspect: true }
            | Session::Recovery {
                detail: Some(_), ..
            } => {
                if key.code == KeyCode::Esc {
                    match &mut form.session {
                        Session::Editing { inspect } => *inspect = false,
                        Session::Recovery { detail, .. } => *detail = None,
                        _ => unreachable!(),
                    }
                    form.reset_reader();
                } else if let Some(scroll) =
                    popup::reader_key(key.code, form.scroll, form.reader.bounds().visible)
                {
                    form.scroll = scroll.min(form.reader.bounds().maximum);
                }
                return vec![];
            }
            Session::Editing { inspect } => match key.code {
                KeyCode::F(3) => return vec![form.read_question(None)],
                KeyCode::F(4) => {
                    *inspect = true;
                    form.reset_reader();
                    return vec![];
                }
                _ => form.key(key),
            },
            Session::Recovery { detail, .. } => match key.code {
                KeyCode::Esc => FormAction::Close,
                KeyCode::F(4) if !form.ask.fields.is_empty() => {
                    *detail = Some(Detail::Field);
                    form.reset_reader();
                    return vec![];
                }
                KeyCode::F(6) => {
                    *detail = Some(Detail::Receipt);
                    form.reset_reader();
                    return vec![];
                }
                KeyCode::Down | KeyCode::Tab | KeyCode::Up | KeyCode::BackTab => {
                    let direction = if matches!(key.code, KeyCode::Down | KeyCode::Tab) {
                        1
                    } else {
                        -1
                    };
                    form.selected =
                        popup::move_selection(form.selected, direction, form.rows().len());
                    return vec![];
                }
                _ => return vec![],
            },
        };
        let reply = match action {
            FormAction::Close => {
                self.typed_ask = None;
                return vec![];
            }
            FormAction::Accept(answer) => TypedMessageReply::Accept {
                message_id: form.message_id.clone(),
                answer,
                sender_label: None,
            },
            FormAction::Decline => TypedMessageReply::Decline {
                message_id: form.message_id.clone(),
                sender_label: None,
            },
            FormAction::None => return vec![],
        };
        let request_id = uuid::Uuid::new_v4();
        form.owner_error = None;
        let previous = std::mem::replace(
            &mut form.session,
            Session::Submitting {
                request: request_id,
                unread: None,
            },
        );
        if let Session::Reading(question) = previous {
            form.session = Session::Submitting {
                request: request_id,
                unread: Some(question),
            };
        }
        vec![UiAction::SubmitTypedReply { request_id, reply }]
    }

    pub(super) fn typed_reply_outcome(
        &mut self,
        request_id: uuid::Uuid,
        result: Result<(), H::Error>,
    ) {
        let Some(form) = self
            .typed_ask
            .as_mut()
            .filter(|form| matches!(form.session, Session::Submitting { request, .. } if request == request_id))
        else {
            return;
        };
        match result {
            Ok(()) => {
                self.typed_ask = None;
                let language = H::language(&self.config);
                self.active_view_mut().status =
                    local!(language, "返信を受け付けました", "Reply accepted").into();
            }
            Err(error) => {
                let previous =
                    std::mem::replace(&mut form.session, Session::Editing { inspect: false });
                if H::uncertain_receipt_operation(&error).is_some() {
                    form.session = Session::Recovery {
                        receipt: H::error_details(&error),
                        detail: Some(Detail::Receipt),
                    };
                    form.selected = form.selected.min(form.rows().len().saturating_sub(1));
                    form.reset_reader();
                } else if let Session::Submitting {
                    unread: Some(question),
                    ..
                } = previous
                {
                    form.owner_error = Some((None, plain(H::error_message(&error))));
                    form.session = Session::Reading(question);
                } else if let Some(fields) = H::error_fields(&error)
                    && let (Some(field), Some(keyword)) =
                        (fields["field"].as_str(), fields["keyword"].as_str())
                {
                    form.show_owner_error(field, keyword);
                } else {
                    form.owner_error = Some((None, plain(H::error_message(&error))));
                }
            }
        }
        self.dirty = true;
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod adapter_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn typed_ask_datetime_adapter_preserves_defaults_and_unrecognized_strings() {
        use chrono::Datelike;
        let saved = "2026-01-18T08:30:00+05:30";
        let mut field = Field::new(
            "when",
            &json!({"type":"string","format":"date-time","default":saved}),
            false,
        )
        .unwrap();
        let offset = |time: &NaiveDateTime| {
            let hours = match time.month() {
                1 => -5,
                7 => -4,
                _ => return LocalResult::None,
            };
            LocalResult::Single(FixedOffset::east_opt(hours * 3600).unwrap())
        };
        assert_eq!(
            field
                .value(|_| panic!("do not resolve a default"))
                .ok()
                .flatten(),
            Some(json!(saved))
        );
        field.edited = true;
        for (input, expected) in [
            ("2026-01-18T08:30", "2026-01-18T08:30:00-05:00"),
            ("2026-07-18T08:30:45.125", "2026-07-18T08:30:45.125-04:00"),
            ("2026-07-18T08:30:00Z", "2026-07-18T08:30:00Z"),
            ("2026-07-18T08:30:00+99:00", "2026-07-18T08:30:00+99:00"),
            ("2026-11-01T01:", "2026-11-01T01:"),
        ] {
            field.draft = Some(json!(input));
            assert_eq!(field.value(offset).ok().flatten(), Some(json!(expected)));
        }
        field.draft = Some(json!("2026-03-08T02:30"));
        assert!(matches!(
            field.value(offset),
            Err(InputError::NonexistentLocalTime)
        ));
    }

    #[test]
    fn typed_ask_datetime_adapter_requires_one_of_the_two_overlap_offsets() {
        let mut field = Field::new(
            "when",
            &json!({"type":"string","format":"date-time"}),
            false,
        )
        .unwrap();
        let first = FixedOffset::west_opt(4 * 3600).unwrap();
        let second = FixedOffset::west_opt(5 * 3600).unwrap();
        let offset = |_: &NaiveDateTime| LocalResult::Ambiguous(first, second);
        field.edited = true;
        field.draft = Some(json!("2026-11-01T01:30"));
        let Err(InputError::Overlap(offsets)) = field.value(offset) else {
            panic!("expected two choices")
        };
        assert_eq!(offsets, [first, second]);
        for (selected, expected) in [
            (first, "2026-11-01T01:30:00-04:00"),
            (second, "2026-11-01T01:30:00-05:00"),
        ] {
            field.overlap = Some(Overlap {
                offsets,
                selected: Some(selected),
            });
            assert_eq!(field.value(offset).ok().flatten(), Some(json!(expected)));
        }
    }
}
