//! Bounded provider reset facts; never infer quotas from prose or usage totals.
use super::{ModelError, Value};
use crate::shared::usage_limit::{LimitKind, UsageLimit};
use chrono::{DateTime, Utc};

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
pub(crate) fn parse(value: &Value, now: DateTime<Utc>) -> Option<UsageLimit> {
    parse_for_status(value, now, Some(429))
}
/// The wrapped `litellm.RateLimitError` text form is accepted only for
/// HTTP 429; a different status may merely echo pasted text.
pub(crate) fn parse_for_status(
    value: &Value,
    now: DateTime<Utc>,
    status: Option<u16>,
) -> Option<UsageLimit> {
    let error = value.get("error").filter(|v| !v.is_null()).unwrap_or(value);
    if let Some(text) = error.as_str() {
        return text_for_status(text, now, status);
    }
    object(error, now).or_else(|| {
        let text = error.get("message")?.as_str()?;
        text_for_status(text, now, status)
    })
}
/// Recognizes a bare JSON fact or a `litellm.RateLimitError` message that
/// embeds one. LiteLLM may append diagnostic text after the embedded JSON,
/// so only the first JSON value at a candidate brace is read.
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
pub(crate) fn text(text: &str, now: DateTime<Utc>) -> Option<UsageLimit> {
    text_for_status(text, now, Some(429))
}
pub(crate) fn text_for_status(
    text: &str,
    now: DateTime<Utc>,
    status: Option<u16>,
) -> Option<UsageLimit> {
    const MAX_CANDIDATES: usize = 16;
    if text.len() > 65_536 {
        return None;
    }
    let text = text.trim();
    let rest = if text.starts_with('{') {
        text
    } else {
        if status != Some(429) {
            return None;
        }
        // The marker may follow a short label such as "provider: ".
        let marker = "litellm.RateLimitError";
        let at = text.find(marker)?;
        let rest = &text[at + marker.len()..];
        if !rest.starts_with(':') && !rest.starts_with(char::is_whitespace) {
            return None;
        }
        rest
    };
    rest.match_indices('{')
        .take(MAX_CANDIDATES)
        .find_map(|(at, _)| {
            let value: Value = serde_json::Deserializer::from_str(&rest[at..])
                .into_iter::<Value>()
                .next()?
                .ok()?;
            object(value.get("error").unwrap_or(&value), now)
        })
}
fn object(error: &Value, now: DateTime<Utc>) -> Option<UsageLimit> {
    if ![error.get("type"), error.get("code")]
        .into_iter()
        .flatten()
        .any(|v| v.as_str() == Some("usage_limit_reached"))
    {
        return None;
    }
    let resets_at = if let Some(at) = error.get("resets_at") {
        at.as_i64()?
    } else {
        let seconds = error.get("resets_in_seconds")?.as_u64()?;
        if seconds == 0 {
            return None;
        }
        now.timestamp()
            .checked_add(i64::from(now.timestamp_subsec_nanos() > 0))?
            .checked_add(i64::try_from(seconds).ok()?)?
    };
    reported(resets_at, now).map(|fact| UsageLimit {
        limit_window_minutes: error.get("limit_window_minutes").and_then(Value::as_u64),
        ..fact
    })
}
/// How an agent handler's reported reset stands against Core's clock (#737).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Reported {
    /// A reset the owner can arm.
    Ahead(UsageLimit),
    /// A valid time that is not after `now`: nothing is armed, but a retry can work.
    Passed(DateTime<Utc>),
    /// Omitted, or not a time Core can name: nothing is armed and none is guessed.
    Unknown,
}
pub(crate) fn classify_reported(resets_at: Option<i64>, now: DateTime<Utc>) -> Reported {
    let Some(resets_at) = resets_at else {
        return Reported::Unknown;
    };
    if let Some(fact) = reported(resets_at, now) {
        return Reported::Ahead(fact);
    }
    match DateTime::from_timestamp(resets_at, 0) {
        Some(at) if resets_at > 0 && at.year() <= 9999 => Reported::Passed(at),
        _ => Reported::Unknown,
    }
}
/// A reset the owner can arm: after `now` and inside the supported year range.
/// An agent handler's reported reset (#737) passes the same check as an HTTP body's.
pub(crate) fn reported(resets_at: i64, now: DateTime<Utc>) -> Option<UsageLimit> {
    let at = DateTime::from_timestamp(resets_at, 0)?;
    if at <= now || at.year() > 9999 {
        return None;
    }
    Some(UsageLimit {
        kind: LimitKind::UsageLimitReached,
        resets_at,
        limit_window_minutes: None,
        locally_blocked: false,
    })
}
pub(crate) fn parse_retry_after(
    text: &str,
    now: DateTime<Utc>,
) -> Option<(std::time::Duration, Option<UsageLimit>)> {
    use std::time::Duration;
    let text = text.trim();
    let (delay, reset) = if !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit()) {
        // Preserve oversized delays for transport rather than retrying early.
        let seconds = text.parse::<u64>().unwrap_or(u64::MAX);
        let reset = i64::try_from(seconds)
            .ok()
            .and_then(|seconds| now.timestamp().checked_add(seconds))
            .and_then(|at| at.checked_add(i64::from(now.timestamp_subsec_nanos() > 0)))
            .and_then(|at| DateTime::from_timestamp(at, 0));
        (Duration::from_secs(seconds), reset)
    } else {
        let at = DateTime::parse_from_rfc2822(text).ok()?.with_timezone(&Utc);
        (
            at.signed_duration_since(now).to_std().unwrap_or_default(),
            Some(at),
        )
    };
    let quota = reset
        .filter(|at| delay > Duration::from_secs(600) && at.year() <= 9999)
        .map(|at| UsageLimit {
            kind: LimitKind::RateLimitRetryAfter,
            resets_at: at.timestamp(),
            limit_window_minutes: None,
            locally_blocked: false,
        });
    Some((delay, quota))
}
pub(crate) fn details(fact: &UsageLimit) -> Value {
    let mut value = serde_json::to_value(fact).expect("fixed facts serialize");
    value["resets_at_utc"] = fact.reset_time().into();
    value
}
pub(crate) fn error(fact: UsageLimit) -> ModelError {
    let mut error = ModelError::new(
        "usage_limit",
        format!(
            "{}; resets at {}{}; wait until reset or select another connection/model with /model",
            match fact.kind {
                LimitKind::UsageLimitReached => "usage_limit_reached",
                LimitKind::RateLimitRetryAfter => "rate_limit_retry_after",
            },
            fact.reset_time(),
            fact.limit_window_minutes
                .map(|n| format!(" (window {n} minutes)"))
                .unwrap_or_default()
        ),
    );
    error.usage_limit = Some(Box::new(fact));
    error
}
use chrono::Datelike;

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn a_reported_reset_is_ahead_passed_or_unknown() {
        let now = DateTime::from_timestamp(2_000_000_000, 0).unwrap();
        let before = DateTime::from_timestamp(now.timestamp() - 1, 0).unwrap();
        assert_eq!(classify_reported(None, now), Reported::Unknown);
        assert_eq!(
            classify_reported(Some(before.timestamp()), now),
            Reported::Passed(before)
        );
        assert_eq!(
            classify_reported(Some(now.timestamp()), now),
            Reported::Passed(now)
        );
        assert_eq!(classify_reported(Some(0), now), Reported::Unknown);
        assert_eq!(classify_reported(Some(i64::MAX), now), Reported::Unknown);
        assert!(matches!(
            classify_reported(Some(now.timestamp() + 1), now),
            Reported::Ahead(fact) if fact.resets_at == now.timestamp() + 1
        ));
    }
    #[test]
    fn facts_require_exact_code_and_valid_future_integer_time() {
        let now = DateTime::from_timestamp(1_793_404_800, 0).unwrap();
        let at = now.timestamp() + 3600;
        for value in [
            json!({"error":{"type":"usage_limit_reached","resets_at":at,"limit_window_minutes":10080}}),
            json!({"error":{"code":"usage_limit_reached","resets_at":at}}),
            json!({"error":{"message":format!("litellm.RateLimitError: provider - {}", json!({"error":{"type":"usage_limit_reached","resets_at":at}}))}}),
        ] {
            let fact = parse(&value, now).unwrap();
            assert_eq!(fact.resets_at, at);
            assert_eq!(fact.kind, LimitKind::UsageLimitReached);
            assert!(!fact.locally_blocked);
        }
        let relative = parse(
            &json!({"type":"usage_limit_reached","resets_in_seconds":3600}),
            now,
        )
        .unwrap();
        assert_eq!(relative.resets_at, at);
        for value in [
            json!({"error":{"type":"rate_limit","resets_at":at}}),
            json!({"error":{"type":"usage_limit_reached"}}),
            json!({"error":{"message":"usage_limit_reached, resets tomorrow"}}),
            json!({"type":"usage_limit_reached","resets_at":"1793408400"}),
            json!({"type":"usage_limit_reached","resets_at":at as f64 + 0.5}),
            json!({"type":"usage_limit_reached","resets_at":0}),
            json!({"type":"usage_limit_reached","resets_at":i64::MAX}),
            json!({"type":"usage_limit_reached","resets_in_seconds":-1}),
            json!({"type":"usage_limit_reached","resets_in_seconds":0}),
        ] {
            assert!(parse(&value, now).is_none(), "{value}");
        }
        assert!(text("provider says usage_limit_reached", now).is_none());
        // A non-429 status that echoes the wrapped text sets no usage limit.
        let echoed = format!(
            "litellm.RateLimitError: x - {}",
            json!({"error":{"type":"usage_limit_reached","resets_at":at}})
        );
        assert!(text_for_status(&echoed, now, Some(400)).is_none());
        assert!(text_for_status(&echoed, now, None).is_none());
        assert!(
            parse_for_status(&json!({"error":{"message":echoed.clone()}}), now, Some(400))
                .is_none()
        );
        assert!(text_for_status(&echoed, now, Some(429)).is_some());
        let body = json!({"error":{"message":echoed.clone()}});
        assert!(ModelError::provider(Some(400), &body).usage_limit.is_none());
        // ModelError::provider uses the wall clock, so build a live reset.
        let live = Utc::now().timestamp() + 3600;
        let live_body = json!({"error":{"message":format!(
            "litellm.RateLimitError: x - {}",
            json!({"error":{"type":"usage_limit_reached","resets_at":live}})
        )}});
        assert!(
            ModelError::provider(Some(429), &live_body)
                .usage_limit
                .is_some_and(|fact| fact.resets_at == live)
        );
        assert!(
            ModelError::provider(Some(400), &live_body)
                .usage_limit
                .is_none()
        );
        // Exact provider text reported by the owner (HTTP 429), fixed clock.
        let real_now = DateTime::from_timestamp(1_793_860_000, 0).unwrap();
        let real = "provider: litellm.RateLimitError: RateLimitError: ChatgptException - {\"error\":{\"type\":\"usage_limit_reached\",\"message\":\"The usage limit has been reached\",\"plan_type\":\"prolite\",\"resets_at\":1794265668,\"eligible_promo\":null,\"limit_window_minutes\":10080,\"resets_in_seconds\":408856}}. Received Model Group=gpt-6.1-terra\nAvailable Model Group Fallbacks=None";
        let fact = parse(&json!({"error":{"message":real}}), real_now).unwrap();
        assert_eq!(fact.resets_at, 1_794_265_668);
        assert_eq!(fact.kind, LimitKind::UsageLimitReached);
        // Observed shape: LiteLLM wraps a ChatGPT plan limit in a 429 and may
        // append diagnostic text after the embedded JSON.
        let wrapped = format!(
            "litellm.RateLimitError: RateLimitError: ChatgptException - {}\nReceived Model Group=m\nAvailable Model Group Fallbacks=None",
            json!({"error":{"type":"usage_limit_reached","plan_type":"prolite","resets_at":at,"limit_window_minutes":10080,"resets_in_seconds":3600}})
        );
        for value in [
            json!({"error":{"message":wrapped.clone()}}),
            json!({"error":wrapped.clone()}),
        ] {
            let fact = parse(&value, now).unwrap();
            assert_eq!(fact.resets_at, at);
            assert_eq!(fact.limit_window_minutes, Some(10080));
        }
        assert!(
            text(
                &format!(
                    "{} trailing",
                    json!({"type":"usage_limit_reached","resets_at":at})
                ),
                now
            )
            .is_some()
        );
        assert_eq!(
            parse_retry_after("601", now).unwrap().1.unwrap().resets_at,
            now.timestamp() + 601
        );
        assert!(parse_retry_after("600", now).unwrap().1.is_none());
        assert!(
            parse_retry_after("999999999999999999999", now)
                .unwrap()
                .1
                .is_none()
        );
        let fractional = now + chrono::Duration::milliseconds(500);
        assert!(
            parse(
                &json!({"type":"usage_limit_reached","resets_in_seconds":0}),
                fractional
            )
            .is_none()
        );
        assert_eq!(
            parse(
                &json!({"type":"usage_limit_reached","resets_in_seconds":1}),
                fractional
            )
            .unwrap()
            .resets_at,
            now.timestamp() + 2
        );
        assert_eq!(
            parse_retry_after("601", fractional)
                .unwrap()
                .1
                .unwrap()
                .resets_at,
            now.timestamp() + 602
        );
        assert!(text("litellm.RateLimitErrorExample {}", now).is_none());
        let date = (now + chrono::Duration::seconds(3600)).to_rfc2822();
        assert_eq!(
            parse_retry_after(&date, now).unwrap().1.unwrap().resets_at,
            at
        );
    }
}
