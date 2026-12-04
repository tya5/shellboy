//! Admission and validation for the fixed typed-Ask JSON Schema profile.
use crate::protocol::{ApiError, ErrorCode};
use serde_json::{Map, Number, Value, json};
use std::{cmp::Ordering, collections::BTreeSet};

type Object = Map<String, Value>;
type Result<T> = std::result::Result<T, ApiError>;
pub(crate) const SCHEMA_BYTES: usize = 3 * 1024;
pub(crate) const ANSWER_BYTES: usize = 8 * 1024;
const MAX_FIELDS: usize = 32;
const MAX_CHOICES: usize = 64;

fn failure(field: &str, keyword: &str) -> ApiError {
    ApiError::new(
        ErrorCode::InvalidArgument,
        "Typed Ask field did not satisfy the required constraint",
    )
    .details(json!({"field": field, "keyword": keyword}))
}
fn pointer(parent: &str, key: &str) -> String {
    format!("{parent}/{}", key.replace('~', "~0").replace('/', "~1"))
}
pub(crate) fn check_bytes(size: usize, limit: usize) -> Result<()> {
    if size <= limit {
        return Ok(());
    }
    Err(ApiError::new(
        ErrorCode::InputLimit,
        "Typed Ask JSON exceeds its byte limit",
    ))
}
fn sized(object: &Object, limit: usize) -> Result<()> {
    check_bytes(
        serde_json::to_vec(object)
            .map_err(|_| failure("", "object"))?
            .len(),
        limit,
    )
}
fn keywords(object: &Object, allowed: &[&str], path: &str) -> Result<()> {
    if object
        .keys()
        .any(|k| !allowed.contains(&k.as_str()) && !matches!(k.as_str(), "title" | "description"))
    {
        return Err(failure(path, "unsupported_keyword"));
    }
    for k in ["title", "description"] {
        if object.get(k).is_some_and(|v| !v.is_string()) {
            return Err(failure(path, k));
        }
    }
    Ok(())
}
fn counts(o: &Object, min: &str, max: &str, path: &str) -> Result<(u64, u64)> {
    let read = |k, default| {
        o.get(k)
            .map_or(Ok(default), |v| v.as_u64().ok_or_else(|| failure(path, k)))
    };
    let a = read(min, 0)?;
    let b = read(max, u64::MAX)?;
    if a > b {
        return Err(failure(path, max));
    }
    Ok((a, b))
}
fn choices<'a>(v: &'a Value, path: &str) -> Result<BTreeSet<&'a str>> {
    let array = v
        .as_array()
        .filter(|a| !a.is_empty() && a.len() <= MAX_CHOICES)
        .ok_or_else(|| failure(path, "choices"))?;
    let mut set = BTreeSet::new();
    for v in array {
        let o = v
            .as_object()
            .filter(|o| o.len() == 2 && o.get("title").is_some_and(Value::is_string))
            .ok_or_else(|| failure(path, "choices"))?;
        if !set.insert(
            o.get("const")
                .and_then(Value::as_str)
                .ok_or_else(|| failure(path, "const"))?,
        ) {
            return Err(failure(path, "choices"));
        }
    }
    Ok(set)
}
fn represented_int(n: &Number) -> Option<i128> {
    n.as_i64()
        .map(i128::from)
        .or_else(|| n.as_u64().map(i128::from))
}
// Only wire integers and exact integral decimal tokens normalized at ingress qualify.
fn integer(n: &Number) -> bool {
    represented_int(n).is_some_and(|value| value.abs() <= 9_007_199_254_740_991)
}

#[cfg(test)]
fn parse_json(bytes: &[u8]) -> serde_json::Result<Value> {
    decode_json(serde_json::from_slice(bytes)?, 0)
}

pub(crate) fn decode_json(
    raw: &serde_json::value::RawValue,
    depth: usize,
) -> serde_json::Result<Value> {
    use crate::unique_json::RawMembers;
    use serde_json::value::RawValue;
    let invalid = |msg| <serde_json::Error as serde::de::Error>::custom(msg);
    if depth > 8 {
        return Err(invalid("typed JSON exceeds its nesting limit"));
    }
    let text = raw.get();
    match text.as_bytes()[0] {
        b'{' => {
            let RawMembers(entries) = serde_json::from_str(text)?;
            let mut out = Map::new();
            for (key, child) in entries {
                if out.contains_key(&key) {
                    return Err(invalid("duplicate object key"));
                }
                out.insert(key, decode_json(child, depth + 1)?);
            }
            Ok(Value::Object(out))
        }
        b'[' => serde_json::from_str::<Vec<&RawValue>>(text)?
            .into_iter()
            .map(|child| decode_json(child, depth + 1))
            .collect::<serde_json::Result<Vec<_>>>()
            .map(Value::Array),
        b'-' | b'0'..=b'9' => {
            let value: Value = serde_json::from_str(text)?;
            Ok(exact_wire_integer(text).map(Value::Number).unwrap_or(value))
        }
        _ => serde_json::from_str(text),
    }
}

fn exact_wire_integer(raw: &str) -> Option<Number> {
    let (negative, digits) = raw.strip_prefix('-').map_or((false, raw), |s| (true, s));
    let (mantissa, exp) = digits.split_once(['e', 'E']).unwrap_or((digits, "0"));
    let (whole, frac) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    let digits = format!("{whole}{frac}");
    let significant = digits.trim_start_matches('0');
    if significant.is_empty() {
        return Some(0.into());
    }
    let scale = exp.parse::<i64>().ok()?.checked_sub(frac.len() as i64)?;
    let (digits, zeros) = if scale < 0 {
        let cut = significant
            .len()
            .checked_sub(usize::try_from(scale.unsigned_abs()).ok()?)?;
        let (digits, tail) = significant.split_at(cut);
        if tail.bytes().any(|b| b != b'0') {
            return None;
        }
        (digits, 0)
    } else {
        (significant, usize::try_from(scale).ok()?)
    };
    if digits.len().checked_add(zeros)? > 20 {
        return None;
    }
    let integer = digits.parse::<i128>().ok()? * 10_i128.pow(zeros as u32);
    if negative {
        i64::try_from(-integer).ok().map(Number::from)
    } else {
        u64::try_from(integer).ok().map(Number::from)
    }
}

fn numeric_cmp(a: &Number, b: &Number) -> Ordering {
    match (represented_int(a), represented_int(b)) {
        (Some(a), Some(b)) => a.cmp(&b),
        _ => a
            .as_f64()
            .unwrap()
            .partial_cmp(&b.as_f64().unwrap())
            .unwrap(),
    }
}

fn date(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 10
        && b[4] == b'-'
        && b[7] == b'-'
        && b.iter()
            .enumerate()
            .all(|(i, c)| matches!(i, 4 | 7) || c.is_ascii_digit())
        && chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").is_ok()
}
fn format(s: &str, kind: &str) -> bool {
    match kind {
        "date" => date(s),
        "date-time" => {
            s.get(..10).is_some_and(date)
                && matches!(s.as_bytes().get(10), Some(b'T' | b't'))
                && chrono::DateTime::parse_from_rfc3339(s).is_ok()
        }
        "uri" => {
            s.bytes()
                .all(|b| b.is_ascii_graphic() && !b"<>\"{}|\\^`".contains(&b))
                && s.bytes()
                    .enumerate()
                    .filter(|(_, b)| *b == b'%')
                    .all(|(i, _)| {
                        s.as_bytes()
                            .get(i + 1..i + 3)
                            .is_some_and(|b| b.iter().all(u8::is_ascii_hexdigit))
                    })
                && url::Url::parse(s).is_ok()
        }
        "email" => email(s),
        _ => false,
    }
}

fn email(s: &str) -> bool {
    let Some((local, host)) = s.rsplit_once('@') else {
        return false;
    };
    if local.is_empty() || local.len() > 64 {
        return false;
    }
    let local_ok = if let Some(quoted) = local.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
        let mut chars = quoted.chars();
        !quoted.is_empty()
            && std::iter::from_fn(|| {
                chars.next().map(|ch| {
                    if ch == '\\' {
                        chars.next().is_some_and(|ch| ch.is_ascii_graphic())
                    } else {
                        matches!(ch, '\t' | ' ' | '!' | '#'..='[' | ']'..='~')
                    }
                })
            })
            .all(|valid| valid)
    } else {
        local.split('.').all(|atom| {
            !atom.is_empty()
                && atom
                    .chars()
                    .all(|ch| ch.is_ascii_alphanumeric() || "!#$%&'*+-/=?^_`{|}~".contains(ch))
        })
    };
    if !local_ok {
        return false;
    }
    if let Some(literal) = host.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        return if let Some(ip) = literal.strip_prefix("IPv6:") {
            ip.parse::<std::net::Ipv6Addr>().is_ok()
        } else {
            literal.parse::<std::net::Ipv4Addr>().is_ok()
        };
    }
    host.len() <= 253
        && host.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
}

enum Rule<'a> {
    String {
        bounds: (u64, u64),
        format: Option<&'a str>,
    },
    Numeric {
        integer: bool,
        min: Option<&'a Number>,
        max: Option<&'a Number>,
    },
    Boolean,
    Choice(BTreeSet<&'a str>),
    Multi {
        values: BTreeSet<&'a str>,
        bounds: (u64, u64),
    },
}
impl<'a> Rule<'a> {
    fn parse(o: &'a Object, path: &str) -> Result<Self> {
        let rule = match o.get("type").and_then(Value::as_str) {
            Some("string") if o.contains_key("oneOf") => {
                keywords(o, &["type", "oneOf", "default"], path)?;
                Self::Choice(choices(&o["oneOf"], path)?)
            }
            Some("string") => {
                keywords(
                    o,
                    &["type", "minLength", "maxLength", "format", "default"],
                    path,
                )?;
                let format = o
                    .get("format")
                    .map(|v| {
                        v.as_str()
                            .filter(|f| matches!(*f, "email" | "uri" | "date" | "date-time"))
                            .ok_or_else(|| failure(path, "format"))
                    })
                    .transpose()?;
                Self::String {
                    bounds: counts(o, "minLength", "maxLength", path)?,
                    format,
                }
            }
            Some(kind @ ("number" | "integer")) => {
                keywords(o, &["type", "minimum", "maximum", "default"], path)?;
                let number = |k| {
                    o.get(k)
                        .map(|v| {
                            v.as_number()
                                .filter(|n| kind != "integer" || integer(n))
                                .ok_or_else(|| failure(path, k))
                        })
                        .transpose()
                };
                let (min, max) = (number("minimum")?, number("maximum")?);
                if min.zip(max).is_some_and(|(a, b)| numeric_cmp(a, b).is_gt()) {
                    return Err(failure(path, "maximum"));
                }
                Self::Numeric {
                    integer: kind == "integer",
                    min,
                    max,
                }
            }
            Some("boolean") => {
                keywords(o, &["type", "default"], path)?;
                Self::Boolean
            }
            Some("array") => {
                keywords(
                    o,
                    &["type", "items", "minItems", "maxItems", "default"],
                    path,
                )?;
                let items = o
                    .get("items")
                    .and_then(Value::as_object)
                    .filter(|x| x.len() == 1)
                    .and_then(|x| x.get("anyOf"))
                    .ok_or_else(|| failure(path, "items"))?;
                let values = choices(items, path)?;
                let bounds = counts(o, "minItems", "maxItems", path)?;
                if bounds.0 > values.len() as u64 {
                    return Err(failure(path, "minItems"));
                }
                Self::Multi { values, bounds }
            }
            _ => return Err(failure(path, "type")),
        };
        if let Some(v) = o.get("default") {
            rule.check(v, path).map_err(|_| failure(path, "default"))?;
        }
        Ok(rule)
    }
    fn check(&self, v: &Value, path: &str) -> Result<()> {
        let error = |key| failure(path, key);
        let count = |(a, b), n, lo, hi| {
            if n < a {
                Err(error(lo))
            } else if n > b {
                Err(error(hi))
            } else {
                Ok(())
            }
        };
        match self {
            Self::String {
                bounds,
                format: fmt,
            } => {
                let text = v.as_str().ok_or_else(|| error("type"))?;
                count(
                    *bounds,
                    text.chars().count() as u64,
                    "minLength",
                    "maxLength",
                )?;
                if fmt.is_some_and(|f| !format(text, f)) {
                    return Err(error("format"));
                }
            }
            Self::Numeric {
                integer: whole,
                min,
                max,
            } => {
                let n = v
                    .as_number()
                    .filter(|n| !whole || integer(n))
                    .ok_or_else(|| error("type"))?;
                if min.is_some_and(|m| numeric_cmp(n, m).is_lt()) {
                    return Err(error("minimum"));
                }
                if max.is_some_and(|m| numeric_cmp(n, m).is_gt()) {
                    return Err(error("maximum"));
                }
            }
            Self::Boolean if v.is_boolean() => {}
            Self::Choice(values) if v.as_str().is_some_and(|s| values.contains(s)) => {}
            Self::Multi { values, bounds } => {
                let a = v.as_array().ok_or_else(|| error("type"))?;
                count(*bounds, a.len() as u64, "minItems", "maxItems")?;
                let mut seen = BTreeSet::new();
                for (i, v) in a.iter().enumerate() {
                    if !v
                        .as_str()
                        .is_some_and(|s| values.contains(s) && seen.insert(s))
                    {
                        return Err(failure(&format!("{path}/{i}"), "choice"));
                    }
                }
            }
            Self::Choice(_) => return Err(error("oneOf")),
            Self::Boolean => return Err(error("type")),
        }
        Ok(())
    }
}

pub(crate) fn validate_schema(schema: &Object) -> Result<()> {
    check(schema, None)
}
pub(crate) fn validate_answer(schema: &Object, answer: &Object) -> Result<()> {
    check(schema, Some(answer))
}
fn check(schema: &Object, answer: Option<&Object>) -> Result<()> {
    sized(schema, SCHEMA_BYTES)?;
    keywords(schema, &["type", "properties", "required"], "")?;
    if schema.get("type").and_then(Value::as_str) != Some("object") {
        return Err(failure("", "type"));
    }
    let props = schema
        .get("properties")
        .and_then(Value::as_object)
        .filter(|p| p.len() <= MAX_FIELDS)
        .ok_or_else(|| failure("", "properties"))?;
    let mut required = BTreeSet::new();
    if let Some(list) = schema.get("required") {
        for key in list.as_array().ok_or_else(|| failure("", "required"))? {
            if !key
                .as_str()
                .is_some_and(|k| props.contains_key(k) && required.insert(k))
            {
                return Err(failure("", "required"));
            }
        }
    }
    if let Some(answer) = answer {
        sized(answer, ANSWER_BYTES)?;
        // Unknown property names can themselves contain answer content.
        if answer.keys().any(|k| !props.contains_key(k)) {
            return Err(failure("", "additionalProperties"));
        }
    }
    for (key, value) in props {
        let path = pointer("", key);
        let rule = Rule::parse(
            value.as_object().ok_or_else(|| failure(&path, "type"))?,
            &path,
        )?;
        if let Some(answer) = answer {
            match answer.get(key) {
                Some(v) => rule.check(v, &path)?,
                None if required.contains(key.as_str()) => return Err(failure(&path, "required")),
                None => {}
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_ask_primitive_verdicts_match_the_draft_oracle() {
        for (rule, good, bad) in [
            (
                json!({"type":"string","minLength":2,"maxLength":2}),
                json!("ab"),
                json!("a"),
            ),
            (
                json!({"type":"string","format":"email"}),
                json!("\"test user\"@example.org"),
                json!("\"test user@example.org"),
            ),
            (
                json!({"type":"string","format":"uri"}),
                json!("urn:example:a"),
                json!("relative"),
            ),
            (
                json!({"type":"string","format":"date"}),
                json!("2024-02-29"),
                json!("2025-02-29"),
            ),
            (
                json!({"type":"string","format":"date-time"}),
                json!("2024-02-29T09:00:00Z"),
                json!("2024-02-29T09:00:00"),
            ),
            (
                json!({"type":"integer","minimum":2,"maximum":4}),
                json!(3),
                json!(3.5),
            ),
            (json!({"type":"number","minimum":2.5}), json!(3.5), json!(2)),
            (json!({"type":"boolean"}), json!(false), json!("false")),
            (
                json!({"type":"string","oneOf":[{"const":"a","title":"A"}]}),
                json!("a"),
                json!("A"),
            ),
            (
                json!({"type":"array","items":{"anyOf":[{"const":"a","title":"A"}]},"minItems":1,"maxItems":1}),
                json!(["a"]),
                json!([]),
            ),
        ] {
            let schema = json!({"type":"object","properties":{"field":rule},"required":["field"]});
            let oracle = jsonschema::draft202012::options()
                .should_validate_formats(true)
                .build(&schema)
                .unwrap();
            for (value, expected) in [(good, true), (bad, false)] {
                let answer = json!({"field":value});
                assert_eq!(oracle.is_valid(&answer), expected, "{schema}");
                assert_eq!(
                    validate_answer(schema.as_object().unwrap(), answer.as_object().unwrap())
                        .is_ok(),
                    expected,
                    "{schema}"
                );
            }
        }
    }

    #[test]
    fn typed_ask_email_rejects_non_ascii_whitespace_and_controls() {
        for value in [
            "a\u{a0}b@example.org",
            "\"a\u{85}b\"@example.org",
            "\"a\u{7f}b\"@example.org",
        ] {
            assert!(!format(value, "email"));
        }
    }

    #[test]
    fn typed_ask_integer_checks_original_fraction_and_exponent() {
        let schema =
            json!({"type":"object","properties":{"n":{"type":"integer"}},"required":["n"]});
        for (raw, expected) in [
            (br#"{"n":1.00000000000000001}"#.as_slice(), false),
            (br#"{"n":9007199254740991.0}"#, true),
            (br#"{"n":9007199254740992.0}"#, false),
            (br#"{"n":-9007199254740992}"#, false),
            (br#"{"n":100e-2}"#, true),
            (br#"{"n":1001e-3}"#, false),
            (br#"{"n":18446744073709551616.0}"#, false),
        ] {
            let answer = parse_json(raw).unwrap();
            assert_eq!(
                validate_answer(schema.as_object().unwrap(), answer.as_object().unwrap()).is_ok(),
                expected,
                "{answer}"
            );
        }
        for key in ["minimum", "maximum", "default"] {
            let raw = format!(
                r#"{{"type":"object","properties":{{"n":{{"type":"integer","{key}":9007199254740992}}}}}}"#
            );
            let schema = parse_json(raw.as_bytes()).unwrap();
            let error = validate_schema(schema.as_object().unwrap()).unwrap_err();
            assert_eq!(error.details.unwrap()["field"], "/n");
        }
        assert_eq!(
            parse_json(br#"{"n":9007199254740991.0}"#).unwrap()["n"].as_u64(),
            Some(9007199254740991)
        );
    }

    #[test]
    fn typed_ask_profile_rejects_unknown_rules_and_checks_exact_large_integers() {
        for rule in [
            json!({"type":"string","pattern":"."}),
            json!({"type":"number","multipleOf":1}),
            json!({"type":"object"}),
            json!({"type":"boolean","default":"false"}),
        ] {
            let schema = json!({"type":"object","properties":{"field":rule}});
            assert!(
                validate_schema(schema.as_object().unwrap()).is_err(),
                "{schema}"
            );
        }
        let schema = json!({"type":"object","properties":{"a/b":{"type":"integer","minimum":9_007_199_254_740_990_u64,"default":9_007_199_254_740_991_u64}},"required":["a/b"]});
        let check = |answer: Value| {
            validate_answer(schema.as_object().unwrap(), answer.as_object().unwrap())
        };
        assert!(check(json!({"a/b":9_007_199_254_740_990_u64})).is_ok());
        assert_eq!(
            check(json!({"a/b":9_007_199_254_740_989_u64}))
                .unwrap_err()
                .details
                .unwrap()["field"],
            "/a~1b"
        );
        assert_eq!(
            check(json!({})).unwrap_err().details.unwrap()["keyword"],
            "required"
        );
    }
}
