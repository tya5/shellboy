//! Activity facts and their shared bounded CLI and TUI labels.
#[derive(
    serde::Serialize,
    serde::Deserialize,
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum ActivityPhase {
    #[default]
    Idle,
    Sending,
    Reflecting,
    Preparing,
    AwaitingModel,
    Retrying,
    Receiving,
    Tools,
    Running,
    Waiting,
    Background,
    Continuing,
    Stopping,
    Recovery,
    Failed,
    Stopped,
    Completed,
}
impl ActivityPhase {
    pub fn is_active(self) -> bool {
        matches!(
            self,
            Self::Sending
                | Self::Reflecting
                | Self::Preparing
                | Self::AwaitingModel
                | Self::Receiving
                | Self::Tools
                | Self::Running
                | Self::Retrying
                | Self::Waiting
                | Self::Stopping
        )
    }

    /// Bounded table label; full descriptions remain available in details.
    pub fn column_label(self) -> &'static str {
        match self {
            Self::Idle => "未実行",
            Self::Sending => "送信中",
            Self::Reflecting => "取得中",
            Self::Preparing => "準備中",
            Self::AwaitingModel => "応答待ち",
            Self::Retrying => "再試行",
            Self::Receiving => "受信中",
            Self::Tools => "ツール中",
            Self::Running => "処理中",
            Self::Waiting => "待機中",
            Self::Background => "背景処理",
            Self::Continuing => "継続中",
            Self::Stopping => "停止中",
            Self::Recovery => "復旧待ち",
            Self::Failed => "異常終了",
            Self::Stopped => "中断済み",
            Self::Completed => "完了",
        }
    }

    pub fn column_label_for(self, language: crate::startup::UiLanguage) -> &'static str {
        if language == crate::startup::UiLanguage::Ja {
            return self.column_label();
        }
        match self {
            Self::Idle => "Idle",
            Self::Sending => "Sending",
            Self::Reflecting => "Loading",
            Self::Preparing => "Preparing",
            Self::AwaitingModel => "Awaiting",
            Self::Retrying => "Retrying",
            Self::Receiving => "Receiving",
            Self::Tools => "Tools",
            Self::Running => "Running",
            Self::Waiting => "Waiting",
            Self::Background => "Background",
            Self::Continuing => "Continuing",
            Self::Stopping => "Stopping",
            Self::Recovery => "Recovery",
            Self::Failed => "Failed",
            Self::Stopped => "Stopped",
            Self::Completed => "Done",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Idle => "入力できます",
            Self::Sending => "送信受付中",
            Self::Reflecting => "保存済み・取得中",
            Self::Preparing => "準備中",
            Self::AwaitingModel => "モデル応答待ち",
            Self::Retrying => "一時的なエラーのため再試行中",
            Self::Receiving => "応答受信中",
            Self::Tools => "ツール処理中",
            Self::Running => "処理中",
            Self::Waiting => "待機中",
            Self::Background => "回答済み背景処理中",
            Self::Continuing => "実行継続中",
            Self::Stopping => "停止処理中",
            Self::Recovery => "復旧待ち",
            Self::Failed => "異常終了",
            Self::Stopped => "中断済み",
            Self::Completed => "完了",
        }
    }

    pub fn label_for(self, language: crate::startup::UiLanguage) -> &'static str {
        if language == crate::startup::UiLanguage::Ja {
            return self.label();
        }
        match self {
            Self::Idle => "Ready for input",
            Self::Sending => "Accepting input",
            Self::Reflecting => "Loading saved input",
            Self::Preparing => "Preparing",
            Self::AwaitingModel => "Waiting for the model",
            Self::Retrying => "Retrying after a temporary error",
            Self::Receiving => "Receiving a response",
            Self::Tools => "Running tools",
            Self::Running => "Running",
            Self::Waiting => "Waiting",
            Self::Background => "Answered; background work continues",
            Self::Continuing => "Continuing",
            Self::Stopping => "Stopping",
            Self::Recovery => "Recovery needed",
            Self::Failed => "Failed",
            Self::Stopped => "Stopped",
            Self::Completed => "Completed",
        }
    }
}

/// Counts recorded by the failed attempt before a finite retry wait.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Deserialize)]
pub struct AutomaticRetrySnapshot {
    pub number: u64,
    pub limit: u64,
    pub delay_ms: u64,
    pub partial_response_discarded: bool,
}
