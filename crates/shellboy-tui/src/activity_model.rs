use crate::presentation::messages::Message;
use shellboy_protocol::{
    activity::{ActivityPhase, AutomaticRetrySnapshot},
    startup::UiLanguage,
};

/// Stable footer vocabulary for the later #35 translation layer.
#[derive(Clone, Copy, Debug)]
pub enum FooterText {
    Observed,
    UnknownAge,
    UsageLimit,
    RateLimit,
    RecoveryActions,
    EndedUnknown,
}
impl FooterText {
    pub fn key(self) -> &'static str {
        match self {
            Self::Observed => "ui.activity.age.observed",
            Self::UnknownAge => "ui.activity.age.unknown",
            Self::UsageLimit => "ui.activity.limit.usage",
            Self::RateLimit => "ui.activity.limit.rate",
            Self::RecoveryActions => "ui.activity.limit.actions",
            Self::EndedUnknown => "ui.activity.ended_unknown",
        }
    }
    pub fn localized(self, language: UiLanguage) -> &'static str {
        if language == UiLanguage::Ja {
            return self.text();
        }
        match self {
            Self::Observed => "Observed ",
            Self::UnknownAge => "Elapsed time unavailable",
            Self::UsageLimit => "Usage limit",
            Self::RateLimit => "Rate limit",
            Self::RecoveryActions => crate::text_width::glyphs::select(
                "Retry is manual after reset · /model to switch connection",
                "Retry is manual after reset | /model to switch connection",
            ),
            Self::EndedUnknown => "End time unavailable",
        }
    }
    pub fn text(self) -> &'static str {
        match self {
            Self::Observed => "観測 ",
            Self::UnknownAge => "経過未取得",
            Self::UsageLimit => "使用量上限",
            Self::RateLimit => "要求頻度の制限",
            Self::RecoveryActions => "待つ・時刻後も明示的に再試行 / /model で接続を選ぶ",
            Self::EndedUnknown => crate::presentation::TIME_TEXT[3].1,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct SavedTiming {
    pub generation: Option<i64>,
    pub attempt_started_at: Option<String>,
    pub tool_started_at: Option<String>,
    pub wall_at: Option<chrono::DateTime<chrono::Utc>>,
    pub ended_at: Option<chrono::DateTime<chrono::FixedOffset>>,
    pub local_offset_seconds: i32,
}
impl PartialEq for SavedTiming {
    fn eq(&self, other: &Self) -> bool {
        self.generation == other.generation
            && self.attempt_started_at == other.attempt_started_at
            && self.tool_started_at == other.tool_started_at
            && self.ended_at == other.ended_at
            && self.local_offset_seconds == other.local_offset_seconds
    }
}
impl Eq for SavedTiming {}

/// Stable stage kinds; their labels are localized only when rendered.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RecoveryStage {
    #[default]
    Unrecorded,
    ModelRequest,
    ModelContextLimit,
}
impl RecoveryStage {
    pub fn localized(self, language: UiLanguage) -> &'static str {
        match self {
            Self::Unrecorded => crate::i18n::local!(
                language,
                "処理（段階の記録なし）",
                "Processing (stage not recorded)"
            ),
            Self::ModelRequest => crate::i18n::local!(language, "モデル要求", "Model request"),
            Self::ModelContextLimit => crate::i18n::local!(
                language,
                "モデル要求（入力容量超過）",
                "Model request (input capacity exceeded)"
            ),
        }
    }
}

fn diagnostic_value(value: Option<u64>) -> String {
    value.map_or_else(|| "?".into(), |number| number.to_string())
}

pub fn saved_recovery_reason_unavailable(language: UiLanguage) -> &'static str {
    crate::i18n::local!(
        language,
        "保存された復旧理由を詳細で確認してください",
        "Review the saved recovery reason in Details."
    )
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecoveryStageDetails {
    pub retries: Option<u64>,
    pub retry_limit: Option<u64>,
    pub request_bytes: Option<u64>,
    pub tool_bytes: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecoveryAuth {
    pub connection: Option<String>,
}

/// Existing saved facts for human recovery; never a new lifecycle state.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RecoverySnapshot<F> {
    pub resolved: bool,
    pub usage_limit: Option<shellboy_protocol::usage_limit::UsageLimit>,
    pub content_filter: Option<F>,
    pub stage: RecoveryStage,
    pub stage_details: Option<RecoveryStageDetails>,
    pub message: String,
    pub message_is_fallback: bool,
    pub guidance: Vec<String>,
    pub auth: Option<RecoveryAuth>,
    pub pending_messages: u64,
    pub saved_tool_results: u64,
    pub live_shells: u64,
    pub uncollected_shells: u64,
    pub counts_capped: bool,
    pub stop_reason: Option<String>,
}
impl<F> RecoverySnapshot<F> {
    pub fn stage_localized(&self, language: UiLanguage) -> String {
        let stage = self.stage.localized(language);
        let Some(details) = &self.stage_details else {
            return stage.to_owned();
        };
        match language {
            UiLanguage::En => format!(
                "{stage} | Retry {}/{}; request: {} B; tool: {} B",
                diagnostic_value(details.retries),
                diagnostic_value(details.retry_limit),
                diagnostic_value(details.request_bytes),
                diagnostic_value(details.tool_bytes)
            ),
            UiLanguage::Ja => {
                let separator = crate::text_width::glyphs::separator();
                format!(
                    "{stage}{separator}再試行 {}/{}{separator}要求 {}B{separator}ツール {}B",
                    diagnostic_value(details.retries),
                    diagnostic_value(details.retry_limit),
                    diagnostic_value(details.request_bytes),
                    diagnostic_value(details.tool_bytes)
                )
            }
        }
    }

    pub fn message_localized(&self, language: UiLanguage) -> String {
        if self.message_is_fallback {
            saved_recovery_reason_unavailable(language).to_owned()
        } else {
            self.message.clone()
        }
    }

    pub fn limit_summary_localized(&self, language: UiLanguage) -> Option<String> {
        if language == UiLanguage::Ja {
            return self.limit_summary_ja();
        }
        let limit = self.usage_limit?;
        let at = chrono::DateTime::from_timestamp(limit.resets_at, 0)?;
        let kind = match limit.kind {
            shellboy_protocol::usage_limit::LimitKind::UsageLimitReached => FooterText::UsageLimit,
            shellboy_protocol::usage_limit::LimitKind::RateLimitRetryAfter => FooterText::RateLimit,
        }
        .localized(language);
        Some(match limit.limit_window_minutes {
            Some(n) => crate::text_width::glyphs::formatted!(
                "{kind} · Resets {} UTC · {n}-minute window",
                "{kind} | Resets {} UTC | {n}-minute window",
                at.format("%m-%d %H:%M")
            ),
            None => crate::text_width::glyphs::formatted!(
                "{kind} · Resets {} UTC",
                "{kind} | Resets {} UTC",
                at.format("%m-%d %H:%M")
            ),
        })
    }
    fn limit_summary_ja(&self) -> Option<String> {
        let limit = self.usage_limit?;
        let at = chrono::DateTime::from_timestamp(limit.resets_at, 0)?;
        let kind = match limit.kind {
            shellboy_protocol::usage_limit::LimitKind::UsageLimitReached => FooterText::UsageLimit,
            shellboy_protocol::usage_limit::LimitKind::RateLimitRetryAfter => FooterText::RateLimit,
        };
        Some(crate::text_width::glyphs::formatted!(
            "{} · {} UTC{}",
            "{} | {} UTC{}",
            kind.text(),
            at.format("%m-%d %H:%M"),
            limit.limit_window_minutes.map_or(
                String::new(),
                |n| crate::text_width::glyphs::formatted!(" · {n}分枠", " | {n}分枠")
            )
        ))
    }
}
fn connection_test_command(name: &str) -> Option<String> {
    // A control character is not safe to show as a pasteable terminal command.
    if name.chars().any(char::is_control) {
        return None;
    }
    #[cfg(not(windows))]
    let argument = name.replace('\'', "'\\''");
    #[cfg(windows)]
    let argument = {
        // Legacy PowerShell can change double quotes passed to a native executable.
        if name.contains(['"', '‘', '’', '“', '”']) {
            return None;
        }
        name.replace('\'', "''")
    };
    // The attached value also accepts a connection name beginning with a dash.
    Some(format!(
        "shellboy connection test --connection='{argument}'"
    ))
}

pub fn check_connection_hint(connection: Option<&str>, language: UiLanguage) -> String {
    if let Some(command) = connection.and_then(connection_test_command) {
        return match language {
            UiLanguage::En => format!("Check the selected connection: {command}"),
            UiLanguage::Ja => format!("選択した接続を確認: {command}"),
        };
    }
    match (language, connection) {
        (UiLanguage::En, Some(name)) => format!("With shellboy connection test, pass this --connection value: {name:?}"),
        (UiLanguage::Ja, Some(name)) => format!("shellboy connection test の --connection に接続名 {name:?} を指定してください"),
        (UiLanguage::En, None) => "Check the selected connection with shellboy connection test; specify its name with --connection.".into(),
        (UiLanguage::Ja, None) => "shellboy connection test の --connection に選択した接続名を指定してください".into(),
    }
}

pub fn retry_label(retry: &AutomaticRetrySnapshot, language: UiLanguage) -> String {
    let wait = Message::Elapsed {
        ms: retry.delay_ms.div_ceil(1000).saturating_mul(1000),
        decimal: false,
    }
    .render(language);
    // Consequences precede optional progress counts in constrained footers.
    if !retry.possible_duplicate_charge {
        let (number, limit) = (retry.number, retry.limit);
        if retry.reason.is_some() {
            return match language {
                UiLanguage::En => format!("Retry {number}/{limit} in {wait}"),
                UiLanguage::Ja => crate::text_width::glyphs::formatted!(
                    "再試行（{number}/{limit}） · {wait}待機",
                    "再試行（{number}/{limit}） | {wait}待機"
                ),
            };
        }
        return match language {
            UiLanguage::En => crate::text_width::glyphs::formatted!(
                "Request not sent · Retry {number}/{limit} in {wait}",
                "Request not sent | Retry {number}/{limit} in {wait}"
            ),
            UiLanguage::Ja => crate::text_width::glyphs::formatted!(
                "送信前に失敗 · 再試行（{number}/{limit}） · {wait}待機",
                "送信前に失敗 | 再試行（{number}/{limit}） | {wait}待機"
            ),
        };
    }
    match (language, retry.partial_response_discarded) {
        (UiLanguage::En, true) => crate::text_width::glyphs::formatted!(
            "Re-sending may be billed twice · Retry {}/{} in {wait} · Partial response saved; starting over",
            "Re-sending may be billed twice | Retry {}/{} in {wait} | Partial response saved; starting over",
            retry.number,
            retry.limit
        ),
        (UiLanguage::En, false) => crate::text_width::glyphs::formatted!(
            "Re-sending may be billed twice · Retry {}/{} in {wait}",
            "Re-sending may be billed twice | Retry {}/{} in {wait}",
            retry.number,
            retry.limit
        ),
        (UiLanguage::Ja, true) => crate::text_width::glyphs::formatted!(
            "再送は重複課金の可能性 · 再試行（{}/{}） · {wait}待機 · 途中応答を保存して作り直し",
            "再送は重複課金の可能性 | 再試行（{}/{}） | {wait}待機 | 途中応答を保存して作り直し",
            retry.number,
            retry.limit
        ),
        (UiLanguage::Ja, false) => crate::text_width::glyphs::formatted!(
            "再送は重複課金の可能性 · 再試行（{}/{}） · {wait}待機",
            "再送は重複課金の可能性 | 再試行（{}/{}） | {wait}待機",
            retry.number,
            retry.limit
        ),
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AutomaticCompactionSnapshot {
    pub input_tokens: u64,
    pub threshold: u64,
    pub started_at: String,
}
impl AutomaticCompactionSnapshot {
    pub fn label_localized(&self, language: UiLanguage) -> String {
        let input = self.input_tokens;
        let threshold = self.threshold;
        let sep = crate::text_width::glyphs::separator();
        match language {
            UiLanguage::Ja => format!("自動圧縮中{sep}入力 {input} / 閾値 {threshold}"),
            UiLanguage::En => format!("Auto-compacting{sep}Input {input} / threshold {threshold}"),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ContextReductionSummary {
    pub before_characters: u64,
    pub after_characters: u64,
    pub spilled_groups: u64,
    pub omitted_items: u64,
}
impl ContextReductionSummary {
    pub fn localized(self, language: UiLanguage) -> String {
        let Self {
            before_characters,
            after_characters,
            spilled_groups,
            omitted_items,
        } = self;
        match language {
            UiLanguage::En => format!(
                "Context was auto-compacted from {before_characters} to {after_characters} characters after spilling {spilled_groups} groups and omitting {omitted_items} items."
            ),
            UiLanguage::Ja => crate::text_width::glyphs::formatted!(
                "自動縮小済み · spill {spilled_groups}組 · 省略 {omitted_items}件 · {before_characters}→{after_characters} chars",
                "自動縮小済み | spill {spilled_groups}組 | 省略 {omitted_items}件 | {before_characters}>{after_characters} chars"
            ),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ActivitySnapshot<F> {
    pub timing: SavedTiming,
    pub tool_running: bool,
    /// Saved live-Run Revisit count/reservation, projected by the reader.
    pub revisit: Option<String>,
    /// Saved automatic-trim facts for this Turn/generation, if observed.
    pub context_reduction: Option<ContextReductionSummary>,
    /// Last admitted request contained at least one unavailable attachment.
    pub attachment_unavailable: bool,
    /// At least one unavailable attachment had an unrecognized binary format.
    pub attachment_unsupported: bool,
    /// The bounded attempt prefix did not prove all attachment states were read.
    pub attachment_check_limited: bool,
    pub automatic_retry: Option<AutomaticRetrySnapshot>,
    pub automatic_compaction: Option<AutomaticCompactionSnapshot>,
    /// Persisted index pause, read on the existing snapshot cadence.
    pub recovery: Option<RecoverySnapshot<F>>,
    pub run_id: Option<String>,
    pub turn_id: Option<String>,
    pub attempt_id: Option<String>,
    pub phase: ActivityPhase,
    pub turn_in_progress: bool,
    pub live_work: Option<crate::live_work_model::LiveWorkSnapshot>,
    pub waiting_reason: Option<shellboy_protocol::history_reply::RunWaitReason>,
}

/// Selected activity and the counters observed alongside it.
pub struct Projection<F> {
    pub snapshot: ActivitySnapshot<F>,
    pub observed_at: std::time::Instant,
    pub tool_calls: u64,
    pub cancelled_calls: u64,
    pub counts_capped: bool,
}
