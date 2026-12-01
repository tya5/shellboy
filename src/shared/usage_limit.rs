use chrono::DateTime;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LimitKind {
    UsageLimitReached,
    RateLimitRetryAfter,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsageLimit {
    pub kind: LimitKind,
    pub resets_at: i64,
    pub limit_window_minutes: Option<u64>,
    pub locally_blocked: bool,
}

impl UsageLimit {
    pub fn reset_time(&self) -> String {
        DateTime::from_timestamp(self.resets_at, 0)
            .map(|at| at.to_rfc3339())
            .unwrap_or_else(|| "unknown reset".into())
    }
}
