//! One active management response; bounded immutable detail pages, never JSON dumps.
use super::history_reader::ClientPageCursor;
use crate::i18n;
use crate::presentation::{self, PresentationField};
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
use crate::ui::test_host::{TestError, TestHost};
use crate::ui_update::UiUpdate;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde_json::Value;
use shellboy_protocol::startup::UiLanguage;
use shellboy_protocol::{
    Command, DEFAULT_LIST_LIMIT, command_args::*, execution::*, receipt::OperationTarget,
    states::*, wire_defaults::*,
};
use std::mem::size_of;

/// The UI that issued an action, distinct from IDs referenced by that action.
pub(super) enum NoticeOwner {
    Thread(String),
    Draft(String),
}
impl NoticeOwner {
    pub(super) fn capture(
        context: Option<&crate::management_state::ManagementContext>,
        submission: Option<&crate::ui_action::CommandSubmission>,
        thread: Option<&str>,
        draft: Option<&str>,
    ) -> Option<Self> {
        if let Some(context) = context {
            return Some(
                context
                    .owner_thread
                    .clone()
                    .map_or_else(|| Self::Draft(context.owner_draft.clone()), Self::Thread),
            );
        }
        submission
            .map(|source| Self::Draft(source.draft_id.clone()))
            .or_else(|| thread.map(|id| Self::Thread(id.into())))
            .or_else(|| draft.map(|id| Self::Draft(id.into())))
    }
    pub(super) fn update<E, F>(self, text: String) -> UiUpdate<E, F> {
        match self {
            Self::Thread(thread_id) => UiUpdate::Status {
                thread_id: Some(thread_id),
                text,
            },
            Self::Draft(draft_id) => UiUpdate::DraftStatus { draft_id, text },
        }
    }
}
/// Only work status results enable overview navigation; operation lookups do not.
pub(super) fn work_status(command: &Command) -> bool {
    matches!(command, Command::Status(args) if !args.memory)
}
/// Build the existing inspectable field tree, not an IPC response envelope.
pub(super) fn admission_fields<H: crate::host::Host>(
    admission: crate::host::ManagementAdmission<H::Error>,
) -> Value {
    let mut fields = match admission.result {
        Ok(value) if value.is_object() => value,
        Ok(value) => serde_json::json!({"items": value}),
        Err(failure) => {
            let mut error = serde_json::json!({
                "code": H::error_code(&failure.error),
                "message": H::error_message(&failure.error),
            });
            if let Some(hint) = failure.hint {
                error["hint"] = Value::String(hint);
            }
            if let Some(detail) = failure.detail {
                error["details"] = detail;
            }
            serde_json::json!({"error": error})
        }
    };
    if let Some(id) = admission.receipt_id {
        fields["request_operation_id"] = Value::String(id);
    }
    fields
}

pub(super) fn admission_notice<H: crate::host::Host>(
    language: UiLanguage,
    title: &str,
    stop: bool,
    response: &Result<crate::host::ManagementAdmission<H::Error>, H::Error>,
) -> String {
    let id = response
        .as_ref()
        .ok()
        .and_then(|admission| admission.receipt_id.as_deref());
    let status = match response {
        Ok(admission) => admission
            .result
            .as_ref()
            .map(|_| ())
            .map_err(|failure| (H::error_message(&failure.error), failure.uncertain)),
        Err(error) => Err((H::error_message(error), false)),
    };
    completion_notice(language, title, stop, id, status)
}

pub(super) fn reload_notice<H: crate::host::Host>(
    language: UiLanguage,
    title: &str,
    response: &Result<Value, H::Error>,
) -> String {
    completion_notice(
        language,
        title,
        false,
        None,
        response.as_ref().map(|_| ()).map_err(|error| {
            (
                H::error_message(error),
                H::attachment_reload_uncertain(error),
            )
        }),
    )
}

fn completion_notice(
    language: UiLanguage,
    title: &str,
    stop: bool,
    id: Option<&str>,
    result: Result<(), (&str, bool)>,
) -> String {
    let id = id.unwrap_or(i18n::local!(language, "未取得", "Not retrieved"));
    let status = match result {
        Ok(()) if stop => i18n::local!(
            language,
            "停止要求を受け付けました",
            "Stop request accepted"
        )
        .to_owned(),
        Ok(()) => i18n::local!(language, "受付結果: 成功", "Admission result: success").to_owned(),
        Err((_, true)) => i18n::local!(
            language,
            "操作結果は未確認です。再操作の前に照会してください",
            "Operation outcome unknown. Look up the request before retrying"
        )
        .to_owned(),
        Err((message, false)) => match language {
            UiLanguage::Ja => format!("受付結果: 失敗（{message}）"),
            UiLanguage::En => format!("Admission result: failed ({message})"),
        },
    };
    let separator = crate::text_width::glyphs::separator();
    match language {
        UiLanguage::Ja => format!("{status}{separator}{title}{separator}照会ID {id}"),
        UiLanguage::En => format!("{status}{separator}{title}{separator}Request ID {id}"),
    }
}
pub(super) struct Report {
    pub fields: Vec<PresentationField>,
    pub omitted: bool,
    pub detail: Option<Value>,
}
fn heap_bytes(value: &Value) -> usize {
    size_of::<Value>().saturating_add(match value {
        Value::String(text) => text.capacity(),
        Value::Array(items) => {
            items.capacity() * size_of::<Value>() + items.iter().map(heap_bytes).sum::<usize>()
        }
        // Conservative per-entry BTree node/link allowance; actual API frame is finite.
        Value::Object(items) => items
            .iter()
            .map(|(key, value)| key.capacity() + heap_bytes(value) + size_of::<[usize; 16]>())
            .sum(),
        _ => 0,
    })
}
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
pub(super) fn report(value: Value, budget: usize) -> Report {
    report_in::<TestHost>(UiLanguage::Ja, value, budget)
}
pub(super) fn report_in<H: crate::host::Host>(
    language: UiLanguage,
    value: Value,
    budget: usize,
) -> Report {
    let facts = H::management_filter_facts(&value);
    report_with_filter::<H>(language, value, budget, facts)
}

fn report_with_filter<H: crate::host::Host>(
    language: UiLanguage,
    value: Value,
    budget: usize,
    facts: Option<(H::ContentFilterFacts, bool)>,
) -> Report {
    let filter_field = facts.map(|(facts, limited)| {
        let render = presentation::content_filter::details(
            H::filter_reason(&facts),
            H::filter_verdicts(&facts),
            limited,
            H::is_content_filter(&facts),
            language,
        );
        presentation::content_filter::field(render, language)
    });
    let safe = presentation::safe_detail_value_for_language(value, language);
    if safe.get("filters").is_some() && safe.get("items").is_some() {
        return work_report(language, safe, budget);
    }
    let mut fields = presentation::fields::prioritized_fields(
        &safe,
        &[
            "thread_id",
            "run_id",
            "turn_id",
            "operation_id",
            "state",
            "stop_settlement_failure",
            "scope",
            "count",
            "complete",
            "selection_exhausted",
            "global_order_complete",
            "notice",
            "view_limits",
            "view_observation",
            "/client_observation/native_caches/body_bytes/retained",
            "/client_observation/native_caches/body_bytes/pinned",
            "/client_observation/native_caches/body_bytes/limit",
            "/client_observation/native_caches/layout_bytes/retained",
            "/client_observation/native_caches/layout_bytes/pinned",
            "/client_observation/native_caches/layout_bytes/limit",
            "client_observation",
            "/management/coverage_scope",
            "/management/coverage_window/window_complete",
            "/management/coverage_window/scope_exhausted",
            "/management/coverage",
            "/management/definitions",
            "/management/status",
            "/management/auto_history",
            "/management/auto_kinds",
            "/management/automatic_history_reason",
            "/management/spaces",
            "/blockers/live_run_count",
            "/blockers/stopping_run_count",
            "root_revision",
            "snapshot_only",
            "deletable_now",
            "updated_at",
            "selection",
            "references",
            "observation",
            "targets",
            "downstream",
        ],
    );
    presentation::fields::decorate(&mut fields, &safe);
    for field in &mut fields {
        if let Some(display) =
            presentation::fields::index_recovery_value(&field.key, &field.value, language)
        {
            field.display = Some(display);
        }
    }
    for field in &mut fields {
        if field.display.is_some() {
            let key = field.key.rsplit('/').next().unwrap_or(&field.key);
            if matches!(
                key,
                "state" | "status" | "previous_state" | "startup_state" | "planned_state"
            ) {
                field.display =
                    Some(presentation::fields::state_label_for(&field.value, language).to_owned());
            }
        }
    }
    fields.extend(filter_field);
    fn order(pointer: &str) -> (String, u8, String) {
        let (parent, key) = pointer.rsplit_once('/').unwrap_or(("", pointer));
        let parent = parent
            .split('/')
            .map(|part| {
                part.parse::<usize>()
                    .map(|n| format!("{n:020}"))
                    .unwrap_or_else(|_| part.to_owned())
            })
            .collect::<Vec<_>>()
            .join("/");
        let rank = match key {
            "title" => 0,
            "state" | "status" => 1,
            "thread_id" | "node_id" | "execution_id" => 2,
            "cwd" => 3,
            "request_operation_id" => 90,
            _ => 20,
        };
        (parent, rank, key.to_owned())
    }
    // Keep primary status/permission facts visible before expansive sections.
    // This ordering is shared by result popups; exact pointers/full detail stay
    // unchanged, and nested per-row states do not crowd out the primary state.
    fn summary_rank(pointer: &str) -> u8 {
        match pointer {
            "/state" | "/paused" | "/management/status/paused" => 0,
            "/deletable_now"
            | "/snapshot_only"
            | "/result_uncertain"
            | "/stop_settlement_failure" => 1,
            _ => 2,
        }
    }
    fields.sort_by_cached_key(|field| (summary_rank(&field.key), order(&field.key)));
    fn count(value: &Value) -> usize {
        match value {
            Value::Object(items) => items.values().map(count).sum(),
            Value::Array(items) => 1 + items.iter().map(count).sum::<usize>(),
            _ => 1,
        }
    }
    let omitted = count(&safe) > fields.len() || fields.iter().any(|field| field.value_omitted);
    fields.insert(
        0,
        PresentationField {
            value_omitted: false,
            omission: None,
            display: None,
            key: String::new(),
            label: i18n::local!(language, "すべての詳細を見る", "View all details").into(),
            value: i18n::local!(
                language,
                "Enterで項目ごとの原文・参照を確認",
                "Enter checks each item's original text and references"
            )
            .into(),
        },
    );
    if let Some(error) = safe
        .get("error")
        .and_then(|error| serde_json::from_value::<ErrorCode>(error.get("code")?.clone()).ok())
    {
        let next = match error {
            ErrorCode::InvalidState | ErrorCode::TargetUnavailable => {
                i18n::local!(
                    language,
                    "F8で現在の作業を確認してください。同じ内容の再試行は復旧待ちのときだけ使えます。新しい指示や停止とは別の操作です。",
                    "Check current work with F8. Retry the same content only while awaiting recovery. This is separate from new instructions or stopping."
                )
            }
            ErrorCode::ConfigInvalid => {
                i18n::local!(
                    language,
                    "接続・モデル・作業場所の設定を確認し、原因を直してから明示的に再試行してください。設定変更だけでは再開しません。",
                    "Check connection, model, and working directory settings. Fix the cause, then explicitly retry. Settings changes alone do not resume work."
                )
            }
            ErrorCode::SaveFailed => {
                i18n::local!(
                    language,
                    "保存障害のため新しい操作は停止しています。原因と保存状態を確認してください。",
                    "New operations are stopped because saving failed. Check the cause and saved state."
                )
            }
            _ => {
                i18n::local!(
                    language,
                    "原因と対象をF8の詳細で確認し、必要な対処をしてから再操作してください。保存済み依頼と未受付の操作を区別してください。",
                    "Check the cause and target in F8 details before acting again. Distinguish saved requests from operations that were not accepted."
                )
            }
        };
        fields.insert(
            1,
            PresentationField {
                value_omitted: false,
                omission: None,
                display: None,
                key: String::new(),
                label: i18n::local!(language, "次にできること", "Available next actions").into(),
                value: next.into(),
            },
        );
        if let Some(field) = fields.iter_mut().find(|field| field.key == "/error/hint") {
            field.label = i18n::local!(
                language,
                "対処の補足（原文）",
                "Additional guidance (original)"
            )
            .into();
        }
    }
    let detail =
        (heap_bytes(&safe).saturating_add(size_of::<[usize; 2]>()) <= budget).then_some(safe);
    if detail.is_none() {
        fields.push(PresentationField { value_omitted: false, omission: None, display: None, key: String::new(), label:i18n::local!(language, "詳細の保持", "Detail retention").into(), value:i18n::local!(language, "本文cache予算を超えるため詳細は未保持。対象IDで原文pageを取得、または範囲を絞って再照会してください", "Details exceed the body-cache budget and were not retained. Read an original page by ID or narrow the query").into() });
    }
    Report {
        fields,
        omitted: omitted || detail.is_none(),
        detail,
    }
}

fn work_report(language: UiLanguage, safe: Value, budget: usize) -> Report {
    let text = |value: &Value, key: &str| {
        value
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned()
    };
    let mut fields = Vec::new();
    if let Some(items) = safe.get("items").and_then(Value::as_array) {
        for (index, item) in items.iter().enumerate() {
            let title: String = text(item, "thread_title").chars().take(36).collect();
            let title = if title.trim().is_empty() {
                i18n::local!(language, "件名未設定", "Untitled").to_owned()
            } else {
                title
            };
            let id = text(item, "id");
            let short: String = id.chars().take(8).collect();
            let revisit = item
                .get("revisit")
                .cloned()
                .and_then(|value| {
                    serde_json::from_value::<shellboy_protocol::history_reply::RevisitSummary>(
                        value,
                    )
                    .ok()
                })
                .as_ref()
                .and_then(presentation::revisit_label)
                .map(|label| crate::text_width::glyphs::formatted!(" · {label}", " | {label}"))
                .unwrap_or_default();
            let marker = match text(item, "state").as_str() {
                "failed" | "incomplete" => crate::text_width::glyphs::select("×", "x"),
                "completed" | "exited" | "applied" => "✓",
                "held" | "recovery_wait" => "◷",
                _ => crate::text_width::glyphs::select("●", "*"),
            };
            fields.push(PresentationField {
                value_omitted: false,
                omission: None,
                display: None,
                key: format!("/items/{index}"),
                label: crate::text_width::glyphs::formatted!(
                    "{marker} {} · {}",
                    "{marker} {} | {}",
                    match text(item, "kind").as_str() {
                        "message" => i18n::local!(language, "依頼", "Request"),
                        "run" => i18n::local!(language, "作業", "Work"),
                        "turn" => i18n::local!(language, "応答処理", "Response processing"),
                        "shell" => i18n::local!(language, "コマンド", "Command"),
                        "wait" => i18n::local!(language, "待機", "Wait"),
                        "attempt" | "model_attempt" =>
                            i18n::local!(language, "モデル要求", "Model request"),
                        other => other,
                    },
                    presentation::fields::state_label_for(&text(item, "state"), language)
                ),
                value: crate::text_width::glyphs::formatted!(
                    "{title} · {short} · {}{revisit}",
                    "{title} | {short} | {}{revisit}",
                    presentation::fields::local_time(&text(item, "activity_at"))
                        .unwrap_or_else(|| text(item, "activity_at"))
                ),
            });
        }
    }
    if fields.is_empty() {
        fields.push(PresentationField {
            value_omitted: false,
            omission: None,
            display: None,
            key: "/filters".into(),
            label: i18n::local!(language, "該当する保存状態", "Matching saved states").into(),
            value: if safe.get("next_cursor").and_then(Value::as_str).is_some() {
                i18n::local!(
                    language,
                    "このページは0件（nで続行）",
                    "No entries on this page (n to continue)"
                )
            } else {
                i18n::local!(
                    language,
                    "0件（非表示の終端状態は /status all で確認）",
                    "0 entries (use /status all for hidden terminal states)"
                )
            }
            .into(),
        });
    }
    fields.push(PresentationField {
        value_omitted: false,
        omission: None,
        display: None,
        key: String::new(),
        label: i18n::local!(
            language,
            "観測範囲・全詳細",
            "Observation scope and full details"
        )
        .into(),
        value: i18n::local!(
            language,
            "保存済みの状態。Enterで所属・モデル・参照先・取得時刻を確認",
            "Saved state. Enter checks ownership, model, references, and capture time"
        )
        .into(),
    });
    let detail =
        (heap_bytes(&safe).saturating_add(size_of::<[usize; 2]>()) <= budget).then_some(safe);
    let omitted = detail.is_none();
    if omitted {
        fields.push(PresentationField {
            value_omitted: false,
            omission: None,
            display: None,
            key: String::new(),
            label: i18n::local!(language, "詳細未保持", "Details not retained").into(),
            value: i18n::local!(
                language,
                "cache予算を超えています。F8の作業状態で範囲・件数を絞って再取得",
                "The cache budget was exceeded. Narrow scope/count in F8 Work status, then refresh"
            )
            .into(),
        });
    }
    Report {
        fields,
        omitted,
        detail,
    }
}

/// Human-only saved reference targets; no new Core operation or CLI parser.
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
pub(super) fn follow_target(
    value: &Value,
    pointer: &str,
    mode: crate::ui_action::ManagementFollow,
) -> Result<Command, TestError> {
    follow_target_in::<TestHost>(value, pointer, mode, UiLanguage::Ja)
}

pub(super) fn follow_target_in<H: crate::host::Host>(
    value: &Value,
    pointer: &str,
    mode: crate::ui_action::ManagementFollow,
    language: UiLanguage,
) -> Result<Command, H::Error> {
    use crate::ui_action::ManagementFollow;
    if matches!(mode, ManagementFollow::Inspect | ManagementFollow::Read)
        && let Some((parent, "attachment_id")) = pointer.rsplit_once('/')
    {
        let row = value.pointer(parent).ok_or_else(|| {
            H::error(
                ErrorCode::TargetUnavailable,
                "Saved attachment record is unavailable",
            )
        })?;
        if matches!(mode, ManagementFollow::Read) {
            let source=row.get("source_node_id").and_then(Value::as_str).filter(|s|!s.is_empty()).ok_or_else(||H::error(ErrorCode::TargetUnavailable,"Saved attachment source node is unavailable; select its metadata to inspect saved selection"))?;
            return Ok(Command::HistoryRead(HistoryReadArgs {
                excerpt_chars: None,
                node_ids: None,
                display: None,
                node_id: source.into(),
                end_message_only: false,
                parts: false,
                cursor: None,
                encoding: DEFAULT_ENCODING.into(),
                limit_bytes: MAX_BODY_BYTES,
            }));
        }
        let thread=row.get("thread_id").and_then(Value::as_str).filter(|s|!s.is_empty()).ok_or_else(||H::error(ErrorCode::TargetUnavailable,"The selected attachment record has no explicit Thread; inspect its Thread attachment list"))?;
        let id = row
            .get("attachment_id")
            .and_then(Value::as_str)
            .filter(|id| !id.is_empty())
            .ok_or_else(|| {
                H::error(
                    ErrorCode::TargetUnavailable,
                    "Saved attachment identity is unavailable",
                )
            })?;
        return Ok(Command::AttachmentList(
            shellboy_protocol::command_args::AttachmentListArgs {
                attachment_ids: Some(vec![id.into()]),
                thread_id: Some(thread.into()),
                limit: DEFAULT_LIST_LIMIT,
                cursor: None,
            },
        ));
    }
    follow_in::<H>(value, pointer, mode, language)
}

/// Resolve only explicit saved identifiers and read commands; never execute mutations from a view.
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
pub(super) fn follow(
    value: &Value,
    pointer: &str,
    mode: crate::ui_action::ManagementFollow,
) -> Result<Command, TestError> {
    follow_in::<TestHost>(value, pointer, mode, UiLanguage::Ja)
}

fn follow_in<H: crate::host::Host>(
    value: &Value,
    pointer: &str,
    mode: crate::ui_action::ManagementFollow,
    language: UiLanguage,
) -> Result<Command, H::Error> {
    use crate::ui_action::ManagementFollow;
    let unavailable = || {
        H::error(
            ErrorCode::InvalidArgument,
            i18n::local!(
                language,
                "この項目に対応する参照先がありません。IDの項目を選択してください",
                "No reference target corresponds to this field. Select an ID field."
            ),
        )
    };
    if matches!(mode, ManagementFollow::Next)
        && let Some(window) = value.get("coverage_window")
    {
        let selection: shellboy_protocol::command_args::IndexArgs =
            serde_json::from_value(window.get("selection").cloned().ok_or_else(unavailable)?)
                .map_err(|_| unavailable())?;
        let cursor = window
            .get("next_cursor")
            .and_then(Value::as_str)
            .ok_or_else(|| {
                H::error(
                    ErrorCode::InvalidArgument,
                    i18n::local!(language, "次の範囲はありません", "No next coverage window"),
                )
            })?;
        return Ok(Command::IndexStatus(
            shellboy_protocol::command_args::IndexStatusArgs {
                coverage: true,
                coverage_cursor: Some(cursor.into()),
                ..selection.into()
            },
        ));
    }
    if matches!(mode, ManagementFollow::Next | ManagementFollow::Refresh) {
        let mut args: StatusArgs =
            serde_json::from_value(value.get("filters").cloned().ok_or_else(unavailable)?)
                .map_err(|_| unavailable())?;
        args.cursor = if matches!(mode, ManagementFollow::Next) {
            Some(
                value
                    .get("next_cursor")
                    .and_then(Value::as_str)
                    .ok_or_else(|| {
                        H::error(
                            ErrorCode::InvalidArgument,
                            i18n::local!(language, "次の一覧pageはありません", "No next list page"),
                        )
                    })?
                    .into(),
            )
        } else {
            None
        };
        return Ok(Command::Status(args));
    }
    let selected = value.pointer(pointer).ok_or_else(unavailable)?;
    if let Some(targets) = selected.get("targets").and_then(Value::as_array) {
        let command: Command = if matches!(mode, ManagementFollow::Read) {
            targets
                .iter()
                .filter_map(|value| serde_json::from_value::<Command>(value.clone()).ok())
                .find(|command| matches!(command, Command::ShellRead(_)))
                .ok_or_else(unavailable)?
        } else {
            serde_json::from_value(targets.first().cloned().ok_or_else(unavailable)?)
                .map_err(|_| unavailable())?
        };
        return match command {
            Command::UsageGet(_)
            | Command::OperationGet(_)
            | Command::RunGet(_)
            | Command::TurnGet(_)
            | Command::MessageGet(_)
            | Command::ThreadGet(_)
            | Command::HistoryRead(_)
            | Command::ShellGet(_)
            | Command::ShellRead(_) => Ok(command),
            _ => Err(unavailable()),
        };
    }
    let id = selected.as_str().ok_or_else(unavailable)?.to_owned();
    match pointer.rsplit('/').next().unwrap_or("") {
        "run_id" | "owner_run_id" => Ok(Command::RunGet(RunTarget { run_id: id })),
        "turn_id" => Ok(Command::TurnGet(TurnTarget { turn_id: id })),
        "thread_id" | "origin_thread_id" | "parent_thread_id" => Ok(Command::ThreadGet(
            shellboy_protocol::command_args::ThreadGetArgs {
                include_execution: false,
                thread_id: Some(id),
                display: false,
            },
        )),
        "message_id" => Ok(Command::MessageGet(MessageTarget {
            source_thread_id: None,
            message_id: id,
        })),
        "execution_id" if matches!(mode, ManagementFollow::Read) => {
            Ok(Command::ShellRead(ShellReadArgs {
                expected_owner: None,
                tail: false,
                segments: false,
                execution_id: id,
                cursor: None,
                encoding: None,
                limit_bytes: MAX_BODY_BYTES,
            }))
        }
        "execution_id" => Ok(Command::ShellGet(ExecutionTarget { execution_id: id })),
        "node_id"
        | "source_node_id"
        | "answer_node_id"
        | "end_message_node_id"
        | "request_node_id"
        | "result_node_id" => Ok(Command::HistoryRead(HistoryReadArgs {
            excerpt_chars: None,
            node_ids: None,
            display: None,
            end_message_only: false,
            parts: false,
            node_id: id,
            cursor: None,
            encoding: DEFAULT_ENCODING.into(),
            limit_bytes: MAX_BODY_BYTES,
        })),
        "operation_id" | "request_operation_id" => {
            Ok(Command::OperationGet(OperationTarget { operation_id: id }))
        }
        _ => Err(unavailable()),
    }
}
/// Structural field tree used for explicit detail pages and small fee previews.
fn tree(
    value: &Value,
    path: &str,
    labels: Option<&Value>,
    language: UiLanguage,
    emit: &mut impl FnMut(&str),
) {
    let label = labels
        .map(|root| presentation::fields::human_label(path, root))
        .unwrap_or_else(|| path.to_owned());
    match value {
        Value::Object(items) => {
            if items.is_empty() {
                emit(&format!(
                    "{label}: {}\n",
                    i18n::local!(language, "（空の項目）", "(empty)")
                ));
            }
            for (key, value) in items {
                tree(
                    value,
                    &format!(
                        "{path}/{}",
                        shellboy_protocol::json_pointer::escape_segment(key)
                    ),
                    labels,
                    language,
                    emit,
                );
            }
        }
        Value::Array(items) => {
            emit(&format!(
                "{label}: {} {}\n",
                items.len(),
                i18n::local!(language, "件", "items")
            ));
            for (index, value) in items.iter().enumerate() {
                tree(value, &format!("{path}/{index}"), labels, language, emit);
            }
        }
        Value::String(text) => {
            if !path.is_empty() {
                emit(&label);
                emit(": ");
            }
            emit(text);
            emit("\n");
        }
        _ => emit(&format!("{label}: {value}\n")),
    }
}
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
pub(super) fn index_preview_text(value: &Value) -> String {
    index_preview_text_in(UiLanguage::Ja, value)
}
fn index_preview_text_in(language: UiLanguage, value: &Value) -> String {
    if value.get("paused").and_then(Value::as_bool) == Some(true) {
        let count = |key| value.get(key).and_then(Value::as_u64).unwrap_or_default();
        return format!(
            "{}\n{}: {} · {}: {} · {}: {}\n{}: {} · {}: {}\n{}",
            i18n::local!(
                language,
                "一時停止を解除します。失敗した処理は再試行しません。",
                "Clear the pause without retrying failed work."
            ),
            i18n::local!(language, "再開できる資料", "Sources that may resume"),
            count("sources"),
            i18n::local!(language, "分割前（サイズ不明）", "Unsplit (size unknown)"),
            count("admissions"),
            i18n::local!(language, "準備済み処理", "Prepared jobs"),
            count("prepared_jobs"),
            i18n::local!(language, "保存済み区間", "Saved segments"),
            count("segments"),
            i18n::local!(language, "保存済み文字数", "Saved characters"),
            count("characters"),
            i18n::local!(
                language,
                "現在の件数であり、将来の費用は未見積です。有効な場合は新着の自動索引作成が再開します。一時停止で破棄した処理（索引を戻した際の処理を含む）は、index preview と index backfill で確認して追加してください。",
                "This snapshot is not a cost estimate. Automatic indexing of new messages resumes if enabled. Use index preview and index backfill to find and add work discarded during the pause, including revert work."
            ),
        );
    }
    let mut lines = Vec::new();
    for (key, label) in [
        ("sources", i18n::local!(language, "資料数", "Sources")),
        ("segments", i18n::local!(language, "区間数", "Segments")),
        (
            "characters",
            i18n::local!(language, "対象文字数", "Target characters"),
        ),
        (
            "already_indexed",
            i18n::local!(language, "索引済み", "Already indexed"),
        ),
        (
            "unavailable",
            i18n::local!(language, "取得不能", "Unavailable"),
        ),
    ] {
        let count = value
            .get(key)
            .and_then(Value::as_u64)
            .map(|n| n.to_string())
            .unwrap_or_else(|| i18n::local!(language, "未取得", "Not retrieved").into());
        lines.push(format!("{label}: {count}"));
    }
    if let Some(excluded) = value
        .get("excluded_sources")
        .and_then(Value::as_u64)
        .filter(|n| *n > 0)
    {
        lines.push(format!(
            "{}: {excluded}",
            i18n::local!(
                language,
                "対象外の種類の資料数",
                "Sources of other kinds not included"
            )
        ));
    }
    lines.push(
        match language {
            UiLanguage::Ja => crate::text_width::glyphs::select(
                "API未送信 · 金額は未見積",
                "API未送信 | 金額は未見積",
            ),
            UiLanguage::En => crate::text_width::glyphs::select(
                "No API request sent · Cost not estimated",
                "No API request sent | Cost not estimated",
            ),
        }
        .into(),
    );
    lines.join("\n")
}
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
pub(super) fn index_preview_captured_text(
    value: &Value,
    captured_at: chrono::DateTime<chrono::Utc>,
) -> String {
    index_preview_captured_text_in(UiLanguage::Ja, value, captured_at)
}
pub(super) fn index_preview_captured_text_in(
    language: UiLanguage,
    value: &Value,
    captured_at: chrono::DateTime<chrono::Utc>,
) -> String {
    let preview = index_preview_text_in(language, value);
    let captured = captured_at.to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    match language {
        UiLanguage::Ja => {
            format!("{preview}\n取得時刻: {captured}\n再確認: 対象指定時は P、その他は閉じて再操作")
        }
        UiLanguage::En => format!(
            "{preview}\nCaptured at: {captured}\nRecheck: P for a specified target; otherwise close and repeat the operation"
        ),
    }
}
pub(crate) fn index_scope_label(language: UiLanguage, scope: Option<&IndexArgs>) -> String {
    let space = scope
        .and_then(|args| args.space_id.as_deref())
        .unwrap_or("active");
    match (language, scope) {
        (UiLanguage::En, Some(args)) if args.scope == Some(IndexScope::All) => {
            format!("space={space} / All conversations and retained sources (all)")
        }
        (UiLanguage::En, Some(args)) if !args.thread_ids.is_empty() => {
            let ids = args.thread_ids.join(", ");
            format!("space={space} / Thread IDs: {ids}")
        }
        (UiLanguage::En, _) => {
            format!("space={space} / No target selected. Use /index all or /index threads ID...")
        }
        (UiLanguage::Ja, Some(args)) if args.scope == Some(IndexScope::All) => {
            format!("space={space} / 全会話 / 保持された出典（all）")
        }
        (UiLanguage::Ja, Some(args)) if !args.thread_ids.is_empty() => {
            let ids = args.thread_ids.join(", ");
            format!("space={space} / 会話ID: {ids}")
        }
        (UiLanguage::Ja, _) => {
            format!("space={space} / 対象未選択。/index all または /index threads ID...")
        }
    }
}
pub(crate) fn explicit_index_targets(args: &IndexArgs) -> bool {
    args.scope.is_some() || !args.thread_ids.is_empty() || !args.source_ids.is_empty()
}

pub(super) fn index_preview_confirmation_in(
    language: UiLanguage,
    args: &IndexArgs,
    value: &Value,
    captured_at: chrono::DateTime<chrono::Utc>,
) -> String {
    let (heading, charges) = if value.get("paused").and_then(Value::as_bool) == Some(true) {
        (
            i18n::local!(
                language,
                "索引作成の一時停止を解除",
                "Clear the indexing pause"
            )
            .into(),
            i18n::local!(
                language,
                "処理が再開すると、外部embedding APIの費用が発生する場合があります。",
                "External embedding API charges may follow if work resumes."
            ),
        )
    } else {
        let heading = if explicit_index_targets(args) {
            index_scope_label(language, Some(args))
        } else {
            i18n::local!(
                language,
                "失敗した許可済み索引作業（全体）",
                "Failed authorized index jobs (all)"
            )
            .into()
        };
        (
            heading,
            i18n::local!(
                language,
                "外部embedding APIの費用が発生する場合があります。",
                "External embedding API charges may apply."
            ),
        )
    };
    let preview = index_preview_captured_text_in(language, value, captured_at);
    format!("{heading}\n{preview}\n{charges}")
}
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
fn preview_text(value: &Value) -> String {
    let mut text = String::new();
    tree(value, "", Some(value), UiLanguage::Ja, &mut |part| {
        text.push_str(part)
    });
    text
}
pub(super) fn detail_page<H: crate::host::Host>(
    value: &Value,
    pointer: &str,
    cursor: Option<&str>,
    language: UiLanguage,
) -> Result<(String, Option<String>), H::Error> {
    let selected = value.pointer(pointer).ok_or_else(|| {
        H::error(
            ErrorCode::TargetUnavailable,
            "Selected result field is unavailable; reload the result",
        )
    })?;
    let offset = cursor
        .map(|cursor| {
            let expired = || {
                H::error(
                    ErrorCode::CursorExpired,
                    "cursor no longer matches this query",
                )
            };
            if cursor.len() > 8192 {
                return Err(expired());
            }
            let bytes = URL_SAFE_NO_PAD.decode(cursor).map_err(|_| expired())?;
            let cursor: ClientPageCursor = serde_json::from_slice(&bytes).map_err(|_| expired())?;
            if cursor.version != 1
                || cursor.scope != "ui_management_detail"
                || cursor.filter != pointer
                || cursor.revision != 0
            {
                return Err(expired());
            }
            if cursor.encoding.as_deref() != Some("UTF-8") {
                return Err(H::error(
                    ErrorCode::CursorEncodingMismatch,
                    "cursor encoding changed",
                ));
            }
            cursor
                .last_sort_key
                .parse::<usize>()
                .map_err(|_| H::error(ErrorCode::CursorExpired, "Invalid management detail cursor"))
        })
        .transpose()?
        .unwrap_or(0);
    let limit = offset.saturating_add(MAX_BODY_BYTES as usize);
    let mut text = String::with_capacity(MAX_BODY_BYTES as usize);
    let mut position = 0usize;
    let mut invalid = false;
    // Walk fragments without constructing an unbounded flattened duplicate.
    let mut emit = |part: &str| {
        let start = position;
        position = position.saturating_add(part.len());
        if position <= offset || start >= limit {
            return;
        }
        let lower = offset.saturating_sub(start);
        let mut upper = limit.saturating_sub(start).min(part.len());
        if !part.is_char_boundary(lower) {
            invalid = true;
            return;
        }
        upper = part.floor_char_boundary(upper);
        if lower <= upper {
            text.push_str(&part[lower..upper]);
        }
    };
    if let Value::String(value) = selected {
        emit(value);
    } else {
        tree(selected, "", None, language, &mut emit);
    }
    if invalid || offset > position {
        return Err(H::error(
            ErrorCode::CursorExpired,
            "Management detail cursor is outside this field",
        ));
    }
    let end = offset + text.len();
    Ok((
        text,
        (end < position)
            .then(|| {
                let cursor = ClientPageCursor {
                    version: 1,
                    scope: "ui_management_detail".into(),
                    filter: pointer.into(),
                    last_sort_key: end.to_string(),
                    watermark: 0,
                    revision: 0,
                    encoding: Some("UTF-8".into()),
                };
                serde_json::to_vec(&cursor)
                    .map(|bytes| URL_SAFE_NO_PAD.encode(bytes))
                    .map_err(|_| H::error(ErrorCode::InvalidArgument, "cursor cannot be encoded"))
            })
            .transpose()?,
    ))
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn retry_confirmation_projects_the_pause_and_its_conditional_charge_together() {
        let captured = chrono::DateTime::UNIX_EPOCH;
        for language in [UiLanguage::En, UiLanguage::Ja] {
            let args = IndexArgs::default();
            let paused = serde_json::json!({"paused": true, "sources": 0});
            let unpaused = serde_json::json!({"sources": 0});
            let paused = index_preview_confirmation_in(language, &args, &paused, captured);
            let unpaused = index_preview_confirmation_in(language, &args, &unpaused, captured);
            assert_eq!(
                paused.lines().next(),
                Some(i18n::local!(
                    language,
                    "索引作成の一時停止を解除",
                    "Clear the indexing pause"
                ))
            );
            assert_eq!(
                paused.lines().last(),
                Some(i18n::local!(
                    language,
                    "処理が再開すると、外部embedding APIの費用が発生する場合があります。",
                    "External embedding API charges may follow if work resumes."
                ))
            );
            assert_ne!(paused.lines().next(), unpaused.lines().next());
            assert_ne!(paused.lines().last(), unpaused.lines().last());
        }
    }
    #[test]
    fn preview_text_names_sources_of_other_kinds_only_when_present() {
        for language in [UiLanguage::En, UiLanguage::Ja] {
            let none = serde_json::json!({"sources":1,"segments":1,"characters":1,"already_indexed":0,"unavailable":0,"excluded_sources":0});
            let some = serde_json::json!({"sources":1,"segments":1,"characters":1,"already_indexed":0,"unavailable":0,"excluded_sources":7});
            let before = index_preview_text_in(language, &none);
            let after = index_preview_text_in(language, &some);
            assert_eq!(after.lines().count(), before.lines().count() + 1);
            assert!(after.contains(": 7") && !before.contains(": 7"));
        }
    }
    #[test]
    fn localized_ui_projection_keeps_raw_details_ids_and_captured_time() {
        let captured = chrono::DateTime::parse_from_rfc3339("2026-11-01T12:34:56.789Z")
            .unwrap()
            .with_timezone(&chrono::Utc);
        for language in [UiLanguage::En, UiLanguage::Ja] {
            for count in [0, 1, 2, 1_000_000] {
                let value = serde_json::json!({"sources":count,"segments":count,"characters":count,"already_indexed":count,"unavailable":count});
                let before = value.clone();
                let text = index_preview_captured_text_in(language, &value, captured);
                assert!(text.contains("2026-11-01T12:34:56.789Z"));
                assert!(text.contains(&format!(
                    "{}: {count}",
                    i18n::local!(language, "資料数", "Sources")
                )));
                assert!(text.contains(i18n::local!(
                    language,
                    "API未送信 | 金額は未見積",
                    "No API request sent | Cost not estimated"
                )));
                assert_eq!(value, before);
            }
            let raw = "RAW_PROVIDER 原文 /path~key id-42";
            let response = Err(TestError::new(ErrorCode::InvalidArgument, raw));
            assert!(
                admission_notice::<TestHost>(language, "RAW_TITLE", false, &response).contains(raw)
            );
            assert!(
                admission_notice::<TestHost>(language, "RAW_TITLE", false, &response)
                    .contains("RAW_TITLE")
            );
            let value = serde_json::json!({"error":{"code":ErrorCode::SaveFailed,"message":raw,"hint":raw},"raw_status":"native-state","id":"id-42"});
            let expected =
                crate::presentation::safe_detail_value_for_language(value.clone(), language);
            let localized = report_in::<TestHost>(language, value.clone(), usize::MAX);
            assert_eq!(localized.detail.as_ref(), Some(&expected));
            let reference = report(value, usize::MAX);
            for (field, baseline) in localized.fields.iter().zip(reference.fields.iter()) {
                assert_eq!(field.key, baseline.key);
                if !field.key.is_empty() {
                    assert_eq!(field.value, baseline.value);
                }
            }
            assert!(localized.fields.iter().any(|field| field.label
                == i18n::local!(language, "次にできること", "Available next actions")));
        }
    }

    #[test]
    fn status_receipt_lookup_does_not_enable_overview_navigation() {
        assert!(work_status(&Command::Status(StatusArgs::default())));
        assert!(
            !work_status(&Command::Status(StatusArgs {
                memory: true,
                ..Default::default()
            })),
            "memory facts do not enable activity-list navigation"
        );
        assert!(!work_status(&Command::OperationGet(OperationTarget {
            operation_id: "fixture.0:receipt".into(),
        })));
        assert!(!work_status(&Command::ThreadGet(
            shellboy_protocol::command_args::ThreadGetArgs {
                include_execution: false,
                thread_id: Some("thread".into()),
                display: false,
            }
        )));
    }
    #[test]
    fn explicit_observation_completion_and_repeat_route_survive_field_budget() {
        let value = serde_json::json!({
            "caches": (0..500).map(|i| (format!("cache-{i}"), serde_json::json!(i))).collect::<serde_json::Map<_, _>>(),
            "client_observation": {
                "completed_at": "2026-11-01T00:00:00Z",
                "native_caches": {
                    "body_bytes": {"retained": 512, "pinned": 256, "limit": 1024},
                    "layout_bytes": {"retained": 128, "pinned": 64, "limit": 256}
                },
                "scope": "native memory observation",
                "refresh": "Repeat status --memory explicitly"
            }
        });
        let result = report(value, MAX_FRAME_BYTES);
        for (budget, field, expected) in [
            ("body_bytes", "retained", "512"),
            ("body_bytes", "pinned", "256"),
            ("layout_bytes", "retained", "128"),
            ("layout_bytes", "pinned", "64"),
        ] {
            let pointer = format!("/client_observation/native_caches/{budget}/{field}");
            assert!(
                result
                    .fields
                    .iter()
                    .any(|item| item.key == pointer && item.value == expected)
            );
        }
        assert!(
            result
                .fields
                .iter()
                .any(|field| field.key == "/client_observation/completed_at"
                    && field.value == "2026-11-01T00:00:00Z")
        );
        assert!(
            result
                .fields
                .iter()
                .any(|field| field.key == "/client_observation/refresh"
                    && field.value.contains("explicitly"))
        );
    }
    #[test]
    fn fee_preview_uses_human_structure_while_raw_detail_keeps_pointer_and_values() {
        let value = serde_json::json!({"coverage":{"eligible_sources":3},"sources":5,"segments":7,"characters":0,"already_indexed":2,"unavailable":1});
        let preview = preview_text(&value);
        let index_preview = index_preview_text(&value);
        assert!(index_preview.starts_with("資料数: 5\n区間数: 7\n対象文字数: 0"));
        assert!(index_preview.contains("API未送信 | 金額は未見積"));
        let captured = chrono::DateTime::parse_from_rfc3339("2026-11-01T12:34:56.789Z")
            .unwrap()
            .with_timezone(&chrono::Utc);
        let text = index_preview_captured_text(&value, captured);
        assert!(text.contains("取得時刻: 2026-11-01T12:34:56.789Z"));
        assert!(text.contains("再確認: 対象指定時は P"));
        assert!(preview.contains("索引状況 › 対象資料数: 3"), "{preview}");
        for text in [
            "資料数: 5",
            "区間数: 7",
            "対象文字数: 0",
            "索引済み: 2",
            "取得不能: 1",
        ] {
            assert!(preview.contains(text), "{preview}");
        }
        assert!(!preview.contains("/coverage/") && !preview.contains("eligible_sources"));
        let (raw, cursor) = detail_page::<TestHost>(&value, "", None, UiLanguage::Ja).unwrap();
        assert!(cursor.is_none());
        assert!(raw.contains("/coverage/eligible_sources: 3"), "{raw}");
        let raw_array = serde_json::json!({"items":[1,2]});
        let japanese_count = detail_page::<TestHost>(&raw_array, "", None, UiLanguage::Ja)
            .unwrap()
            .0;
        let english_count = detail_page::<TestHost>(&raw_array, "", None, UiLanguage::En)
            .unwrap()
            .0;
        assert!(japanese_count.contains("/items: 2 件"), "{japanese_count}");
        assert!(english_count.contains("/items: 2 items"), "{english_count}");
        let source_value = serde_json::json!({"state":"running"});
        let english_source = detail_page::<TestHost>(&source_value, "", None, UiLanguage::En)
            .unwrap()
            .0;
        assert!(
            english_source.contains("/state: running"),
            "{english_source}"
        );
        assert_eq!(
            detail_page::<TestHost>(&value, "/coverage/eligible_sources", None, UiLanguage::Ja)
                .unwrap()
                .0,
            ": 3\n"
        );
    }
    #[test]
    fn status_rows_never_have_blank_titles_or_raw_state_labels() {
        let value = serde_json::json!({"filters":{},"items":[{"kind":"message","state":"accepted","thread_title":"","id":"complete-message-id","activity_at":"2026-10-25T00:00:00Z"}]});
        let report = report(value.clone(), MAX_FRAME_BYTES);
        assert_eq!(report.fields[0].label, "* 依頼 | 受付済み");
        assert!(report.fields[0].value.starts_with("件名未設定"));
        assert!(!report.fields[0].value.contains("T00:00:00Z"));
        assert_eq!(report.detail, Some(value));
    }
    #[test]
    fn work_rows_show_revisit_count_and_pending_without_instruction_text() {
        let value = serde_json::json!({"filters":{},"items":[{"kind":"run","state":"live","thread_title":"Work","id":"run","activity_at":"2026-10-25T00:00:00Z","revisit":{"pending":true,"consumed_count":5}}]});
        let projected = report(value.clone(), MAX_FRAME_BYTES);
        assert!(projected.fields[0].value.contains("↻5+"));
        assert_eq!(projected.detail, Some(value));
    }

    #[test]
    fn work_next_keeps_thread_filter_on_an_empty_page_with_a_cursor() {
        let args = StatusArgs {
            thread_id: Some("selected".into()),
            ..Default::default()
        };
        let value = serde_json::json!({"filters":args,"next_cursor":"progress","items":[]});
        assert!(
            matches!(follow(&value, "", crate::ui_action::ManagementFollow::Next).unwrap(),
            Command::Status(next) if next.thread_id.as_deref() == Some("selected")
                && next.cursor.as_deref() == Some("progress"))
        );
    }

    #[test]
    fn work_rows_keep_full_details_and_resolve_only_read_targets() {
        let args = StatusArgs {
            run_id: Some("owner".into()),
            ..Default::default()
        };
        let get = Command::ShellGet(ExecutionTarget {
            execution_id: "shell-full-id".into(),
        });
        let raw = Command::ShellRead(ShellReadArgs {
            expected_owner: None,
            tail: false,
            segments: false,
            execution_id: "shell-full-id".into(),
            cursor: None,
            encoding: None,
            limit_bytes: MAX_BODY_BYTES,
        });
        let value = serde_json::json!({"filters":args,"next_cursor":"page-2","items":[{"kind":"shell","state":"running","thread_title":"調査","id":"shell-full-id","activity_at":"2026-10-25T00:00:00Z","targets":[get,raw]}]});
        let report = report(value.clone(), MAX_FRAME_BYTES);
        assert_eq!(report.fields[0].key, "/items/0");
        assert!(report.fields[0].value.contains("調査"));
        assert_eq!(report.detail, Some(value.clone()));
        assert_eq!(
            follow(
                &value,
                "/items/0",
                crate::ui_action::ManagementFollow::Inspect
            )
            .unwrap(),
            get
        );
        assert_eq!(
            follow(&value, "/items/0", crate::ui_action::ManagementFollow::Read).unwrap(),
            raw
        );
        assert!(
            matches!(follow(&value,"",crate::ui_action::ManagementFollow::Next).unwrap(),Command::Status(a) if a.cursor.as_deref()==Some("page-2") && a.run_id.as_deref()==Some("owner"))
        );
        assert!(
            matches!(follow(&value,"",crate::ui_action::ManagementFollow::Refresh).unwrap(),Command::Status(a) if a.cursor.is_none())
        );
        let dangerous = serde_json::json!({"targets":[Command::RunStop(shellboy_protocol::execution::RunStopTarget::exact("owner".into()))]});
        assert!(follow(&dangerous, "", crate::ui_action::ManagementFollow::Inspect).is_err());
        let english = follow_in::<TestHost>(
            &json!({"other":true}),
            "/missing",
            crate::ui_action::ManagementFollow::Inspect,
            shellboy_protocol::startup::UiLanguage::En,
        )
        .unwrap_err();
        assert!(
            <TestHost as crate::host::Host>::error_message(&english)
                .contains("No reference target"),
            "{english}"
        );
    }
    use serde_json::json;
    #[test]
    fn field_preview_keeps_full_safe_detail_and_utf8_pages() {
        let mut object = serde_json::Map::new();
        for index in 0..150 {
            object.insert(format!("field-{index:03}"), json!(index));
        }
        let text = "日本語😀".repeat(24000);
        object.insert("a/b".into(), json!({"~key":text}));
        object.insert("encrypted_content".into(), json!("opaque"));
        let report = report(Value::Object(object), 8 * 1024 * 1024);
        assert!(report.omitted);
        let detail = report.detail.unwrap();
        assert!(detail.get("encrypted_content").is_none());
        assert_eq!(detail.pointer("/field-149"), Some(&json!(149)));
        let mut actual = String::new();
        let mut cursor = None;
        loop {
            let (page, next) =
                detail_page::<TestHost>(&detail, "/a~1b/~0key", cursor.as_deref(), UiLanguage::Ja)
                    .unwrap();
            assert!(page.len() <= MAX_BODY_BYTES as usize);
            actual.push_str(&page);
            if next.is_none() {
                break;
            }
            cursor = next;
        }
        assert_eq!(actual, text);
        assert!(
            detail_page::<TestHost>(&detail, "/a~1b/~0key", Some("1"), UiLanguage::Ja).is_err()
        );
        let (_, next) =
            detail_page::<TestHost>(&detail, "/a~1b/~0key", None, UiLanguage::Ja).unwrap();
        let code = <TestHost as crate::host::Host>::error_code;
        assert_eq!(
            code(
                &detail_page::<TestHost>(
                    &detail,
                    "/field-149",
                    Some(next.as_deref().expect("first page continues")),
                    UiLanguage::Ja
                )
                .unwrap_err()
            ),
            ErrorCode::CursorExpired
        );
    }
    #[test]
    fn known_fields_have_human_labels_and_keep_exact_pointer_identity() {
        let report = report(
            json!({"items":[{"thread_id":"t","title":"調査","cwd":"/project","state":"idle"}],"future":{"a/b":true}}),
            65536,
        );
        let label = |key: &str| {
            report
                .fields
                .iter()
                .find(|field| field.key == key)
                .unwrap()
                .label
                .as_str()
        };
        assert_eq!(label("/items/0/cwd"), "会話 1 › 作業フォルダー");
        assert_eq!(label("/items/0/title"), "会話 1 › 件名");
        assert_eq!(label("/items/0/state"), "会話 1 › 状態");
        let keys = report
            .fields
            .iter()
            .filter(|field| field.key.starts_with("/items/0/"))
            .map(|field| field.key.as_str())
            .collect::<Vec<_>>();
        assert_eq!(
            keys,
            vec![
                "/items/0/title",
                "/items/0/state",
                "/items/0/thread_id",
                "/items/0/cwd"
            ]
        );
        assert_eq!(label("/future/a~1b"), "future › a/b");
        assert_eq!(
            report.detail.unwrap().pointer("/items/0/title"),
            Some(&json!("調査"))
        );
    }
    #[test]
    fn zero_cache_budget_explicitly_declines_retention() {
        let report = report(json!({"future_field":{"unknown":"still visible"}}), 0);
        assert!(report.omitted && report.detail.is_none());
        assert!(report.fields.iter().any(|field|field.key=="/future_field/unknown"&&field.value=="still visible"));
        assert!(
            report
                .fields
                .iter()
                .any(|field| field.value.contains("未保持"))
        );
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod recovery_hint_tests {
    use super::*;
    #[test]
    fn human_recovery_advice_keeps_the_original_hint_and_identifiers_accessible() {
        let value = serde_json::json!({"request_operation_id":"receipt-id","error":{"code":"invalid_state","message":"Run is not live","hint":"original machine hint"}});
        let report = report(value.clone(), 1024 * 1024);
        assert!(
            report
                .fields
                .iter()
                .any(|field| field.label == "次にできること" && field.value.contains("復旧待ち"))
        );
        assert!(
            report
                .fields
                .iter()
                .any(|field| field.key == "/error/hint" && field.value == "original machine hint")
        );
        assert_eq!(report.detail.unwrap(), value);
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod attachment_reference_tests {
    use super::*;
    use crate::ui_action::ManagementFollow;
    #[test]
    fn next_coverage_window_repeats_the_echoed_selection_with_its_cursor() {
        let value = serde_json::json!({"spaces":[],"coverage_window":{
            "selection":{"scope":null,"space_id":"s","thread_ids":["t"],"source_ids":[]},
            "next_cursor":"CURSOR"}});
        let Command::IndexStatus(args) = follow(
            &value,
            "/coverage_window/next_cursor",
            ManagementFollow::Next,
        )
        .unwrap() else {
            panic!("the next window is an index status read");
        };
        assert!(args.coverage);
        assert_eq!(args.coverage_cursor.as_deref(), Some("CURSOR"));
        assert_eq!(args.space_id.as_deref(), Some("s"));
        assert_eq!(args.thread_ids, ["t"]);
        let last = serde_json::json!({"coverage_window":{
            "selection":{"scope":null,"space_id":null,"thread_ids":[],"source_ids":[]}}});
        assert!(
            follow(
                &last,
                "/coverage_window/next_cursor",
                ManagementFollow::Next
            )
            .is_err()
        );
    }
    #[test]
    fn selected_record_owns_attachment_thread_and_source_without_viewer_fallback() {
        let value = serde_json::json!({"thread_id":"viewer","attachments":[{"thread_id":"foreign","attachment_id":"a","source_node_id":"source"}]});
        assert!(
            matches!(follow_target(&value,"/attachments/0/attachment_id",ManagementFollow::Inspect).unwrap(),Command::AttachmentList(a) if a.thread_id.as_deref()==Some("foreign") && a.attachment_ids.as_deref()==Some(&["a".to_owned()]))
        );
        assert!(
            matches!(follow_target(&value,"/attachments/0/attachment_id",ManagementFollow::Read).unwrap(),Command::HistoryRead(a) if a.node_id=="source")
        );
        assert!(
            matches!(follow(&value,"/attachments/0/source_node_id",ManagementFollow::Inspect).unwrap(),Command::HistoryRead(a) if a.node_id=="source")
        );
        let missing =
            serde_json::json!({"thread_id":"viewer","attachments":[{"attachment_id":"a"}]});
        assert!(
            follow_target(
                &missing,
                "/attachments/0/attachment_id",
                ManagementFollow::Inspect
            )
            .is_err()
        );
        assert!(
            follow_target(
                &missing,
                "/attachments/0/attachment_id",
                ManagementFollow::Read
            )
            .is_err()
        );
        assert!(
            follow_target(
                &value,
                "/attachments/9/attachment_id",
                ManagementFollow::Inspect
            )
            .is_err()
        );
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod saved_review_field_tests {
    use super::*;
    #[test]
    fn primary_index_pause_state_precedes_expansive_management_sections() {
        let value = serde_json::json!({
            "management": {
                "status": {"paused": false, "counts": {
                    "done": {"value": 200, "complete": true},
                    "pending": {"value": 0, "complete": true}
                }},
                "coverage": {"not_indexed_sources": 0},
                "definitions": {"not_indexed_sources": "Current visible source coverage"},
                "spaces": (0..50).map(|i| serde_json::json!({
                    "id": format!("space-{i}"), "state": "active"
                })).collect::<Vec<_>>()
            }
        });
        let result = report(value.clone(), 8 * 1024 * 1024);
        // The common original-detail action stays first; primary saved state
        // must follow it, independent of the number of admitted section rows.
        assert_eq!(result.fields[1].key, "/management/status/paused");
        assert_eq!(result.fields[1].value, "false");
        assert!(result.fields[1].label.ends_with("一時停止"));
        for section in [
            "/management/coverage/not_indexed_sources",
            "/management/definitions/not_indexed_sources",
            "/management/spaces",
        ] {
            assert!(result.fields.iter().any(|field| field.key == section));
        }
        assert_eq!(result.detail, Some(value));
    }
    #[test]
    fn dense_blockers_cannot_hide_snapshot_permission_scope_or_reference_limits() {
        let value = serde_json::json!({"thread_id":"root","snapshot_only":true,"deletable_now":false,"root_revision":4,"blockers":{"live_run_count":50,"stopping_run_count":0,"runs":(0..50).map(|i|serde_json::json!({"id":format!("run-{i}"),"thread_id":format!("child-{i}"),"state":"live"})).collect::<Vec<_>>()},"selection":{"thread_count":50},"references":{"shared_path_nodes":3},"observation":{"references_complete":false},"view_observation":{"observed_at":"read-time"}});
        let report = report(value.clone(), 8 * 1024 * 1024);
        for (key, value) in [
            ("/thread_id", "root"),
            ("/snapshot_only", "true"),
            ("/deletable_now", "false"),
            ("/root_revision", "4"),
            ("/blockers/live_run_count", "50"),
            ("/blockers/stopping_run_count", "0"),
            ("/selection/thread_count", "50"),
            ("/references/shared_path_nodes", "3"),
            ("/observation/references_complete", "false"),
            ("/view_observation/observed_at", "read-time"),
        ] {
            assert_eq!(
                report
                    .fields
                    .iter()
                    .find(|field| field.key == key)
                    .map(|field| field.value.as_str()),
                Some(value),
                "missing {key}"
            );
        }
        assert!(report.omitted);
        assert_eq!(report.detail, Some(value));
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod content_filter_tests {
    use super::*;
    #[test]
    fn turn_and_run_recovery_details_keep_raw_hint_and_localize_only_generated_advice() {
        let hint = r#"{"code":"io_failed","message":"raw provider reason"}"#;
        let facts = crate::ui::test_host::FilterFacts::new(
            serde_json::json!("content_filter"),
            vec![
                (
                    "protected_material_code/filtered",
                    Some(serde_json::json!(true)),
                ),
                (
                    "protected_material_code/detected",
                    Some(serde_json::json!(true)),
                ),
                ("protected_material_code/severity", None),
            ],
        );
        for language in [UiLanguage::En, UiLanguage::Ja] {
            let source = serde_json::json!({"run_id":"saved-run","turn_id":"saved-turn","recovery_hint":hint});
            let report = report_with_filter::<TestHost>(
                language,
                source.clone(),
                1024 * 1024,
                Some((facts.clone(), false)),
            );
            let field = report
                .fields
                .iter()
                .find(|f| {
                    f.key.is_empty() && f.value.contains("protected_material_code/filtered=true")
                })
                .unwrap();
            let text = field.displayed();
            for expected in [
                "protected_material_code/filtered=true",
                "/retry",
                "/detach",
                "cp",
                "curl",
            ] {
                assert!(text.contains(expected), "{text}");
            }
            assert!(text.contains(match language {
                UiLanguage::Ja => "不明",
                UiLanguage::En => "Unknown",
            }));
            assert_eq!(
                report.detail.unwrap(),
                presentation::safe_detail_value_for_language(source, language)
            );
        }
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod opaque_filter_string_tests {
    use super::*;

    #[test]
    fn content_filter_json_looking_string_values_are_not_decoded() {
        let raw = r#"{"provider":"still opaque"}"#;
        let facts = crate::ui::test_host::FilterFacts::new(
            serde_json::json!("content_filter"),
            vec![(
                "protected_material_code/diagnostic",
                Some(serde_json::json!(raw)),
            )],
        );
        let source = serde_json::json!({"recovery_hint": raw});
        let expected = format!("/diagnostic={}", serde_json::json!(raw));
        for language in [
            shellboy_protocol::startup::UiLanguage::En,
            shellboy_protocol::startup::UiLanguage::Ja,
        ] {
            let report = report_with_filter::<TestHost>(
                language,
                source.clone(),
                1024 * 1024,
                Some((facts.clone(), false)),
            );
            assert!(
                report
                    .fields
                    .iter()
                    .any(|f| f.key.is_empty() && f.value.contains(&expected))
            );
            assert_eq!(
                report.detail.unwrap(),
                presentation::safe_detail_value_for_language(source.clone(), language)
            );
        }
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod completion_review_tests {
    use super::*;
    #[test]
    fn lost_native_archive_reply_is_unknown_and_keeps_receipt_lookup() {
        let id = "00000000-0000-4000-8000-000000000001:00000000-0000-4000-8000-000000000002";
        let admission = || crate::host::ManagementAdmission {
            result: Err(crate::host::ManagementFailure {
                error: TestError::new(ErrorCode::IoFailed, "lost reply"),
                uncertain: true,
                hint: None,
                detail: None,
            }),
            receipt_id: Some(id.into()),
        };
        let result = admission_fields::<TestHost>(admission());
        assert!(
            matches!(follow(&result, "/request_operation_id", crate::ui_action::ManagementFollow::Inspect).unwrap(), Command::OperationGet(args) if args.operation_id == id)
        );
        let response = Ok(admission());
        let english = admission_notice::<TestHost>(UiLanguage::En, "Archive", false, &response);
        assert!(english.contains("Operation outcome unknown") && english.contains(id));
        assert!(!english.contains("Admission result: failed"));
        assert!(
            admission_notice::<TestHost>(UiLanguage::Ja, "Archive", false, &response)
                .contains("結果は未確認")
        );
    }

    #[test]
    fn failed_admission_has_ascii_english_punctuation_and_unchanged_japanese() {
        let response = Err(TestError::new(ErrorCode::IoFailed, "raw error"));
        let english = admission_notice::<TestHost>(UiLanguage::En, "fixture", false, &response);
        assert!(english.contains("Admission result: failed (raw error)"));
        assert!(english.is_ascii());
        let japanese = admission_notice::<TestHost>(UiLanguage::Ja, "fixture", false, &response);
        assert!(japanese.contains("受付結果: 失敗（raw error）"));
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod index_recovery_reason_tests {
    use super::*;

    #[test]
    fn manual_rebuild_reason_is_bilingual_without_changing_raw_saved_values() {
        let raw = "other saved reason; index_manual_rebuild_required";
        let saved = serde_json::json!({"management":{"status":{"reason":raw}}});
        for (language, expected) in [
            (UiLanguage::En, "manual rebuild required"),
            (UiLanguage::Ja, "手動再構築が必要"),
        ] {
            let report = report_in::<TestHost>(language, saved.clone(), usize::MAX);
            let field = report
                .fields
                .iter()
                .find(|field| field.key == "/management/status/reason")
                .unwrap();
            assert_eq!(field.value, raw);
            assert!(
                field.displayed().contains(expected),
                "{}",
                field.displayed()
            );
            assert!(field.displayed().starts_with("other saved reason; "));
            assert_eq!(
                report.detail.as_ref().unwrap()["management"]["status"]["reason"],
                raw
            );
        }
    }
}
