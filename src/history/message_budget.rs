//! Whole optional message fields are charged against the exact response envelope.
use crate::protocol::{MAX_FRAME_BYTES, Response};
use serde_json::Value;
use shellboy_protocol::history_reply::MessageProvenance;

const MAX_RELATION_BYTES: usize = 4096;

// Only official optional message/notification slots may be omitted; text stays intact.
pub(crate) enum Slots {
    Body,
    Nodes(&'static str),
}

pub(crate) fn fit(response: &mut Response<Value>, slots: Slots) -> Result<(), serde_json::Error> {
    // These paths are supplied by the operation's typed response boundary, never payload keys.
    // Nodes inherits history list/window's existing maximum of 200, owned by this response.
    let paths = match slots {
        Slots::Body => vec!["/provenance".to_owned()],
        Slots::Nodes(path) => {
            let count = response
                .result
                .as_ref()
                .and_then(|r| r.pointer(path))
                .and_then(Value::as_array)
                .map_or(0, Vec::len);
            if count > 200 {
                return Err(<serde_json::Error as serde::ser::Error>::custom(
                    "history node count exceeds response bound",
                ));
            }
            (0..count)
                .map(|i| format!("{path}/{i}/provenance"))
                .collect()
        }
    };
    let mut saved = Vec::with_capacity(paths.len() * 2);
    for path in &paths {
        for field in ["message", "notification"] {
            let value = response
                .result
                .as_mut()
                .and_then(|r| r.pointer_mut(path))
                .and_then(Value::as_object_mut)
                .and_then(|p| p.remove(field));
            saved.push((path, field, value));
        }
    }
    let mut used = serde_json::to_vec(response)?.len();
    let mut schemas = Vec::new();
    for (path, field, value) in saved {
        let Some(mut value) = value else { continue };
        let schema = if field == "message" {
            value
                .as_object_mut()
                .and_then(|o| o.remove("answer_schema"))
        } else {
            None
        };
        let schema = schema.filter(|schema| {
            value.get("expect_reply") == Some(&Value::Bool(true)) && schema.is_object()
        });
        let bytes = serde_json::to_vec(&value)?;
        let valid = match field {
            "message" => serde_json::from_value::<MessageProvenance>(value.clone())
                .ok()
                .is_some_and(|relation| {
                    bytes.len() <= MAX_RELATION_BYTES && valid(&value, &relation)
                }),
            "notification" => std::str::from_utf8(&bytes)
                .ok()
                .and_then(super::notification::decode)
                .is_some(),
            _ => false,
        };
        if !valid {
            continue;
        }
        let Some(provenance) = response
            .result
            .as_mut()
            .and_then(|r| r.pointer_mut(path))
            .and_then(Value::as_object_mut)
        else {
            continue;
        };
        let charge = serde_json::to_vec(field)?.len()
            + 1
            + bytes.len()
            + usize::from(!provenance.is_empty());
        if used
            .checked_add(charge)
            .is_some_and(|total| total <= MAX_FRAME_BYTES)
        {
            used += charge;
            provenance.insert(field.into(), value);
            if let Some(schema) = schema {
                schemas.push((path, schema, bytes.len()));
            }
        }
    }
    // A form must not displace any base relation or truncate a schema.
    for (path, schema, base) in schemas {
        let Some(message) = response
            .result
            .as_mut()
            .and_then(|r| r.pointer_mut(path))
            .and_then(Value::as_object_mut)
            .and_then(|p| p.get_mut("message"))
            .and_then(Value::as_object_mut)
        else {
            continue;
        };
        let charge = b",\"answer_schema\":".len() + serde_json::to_vec(&schema)?.len();
        if base + charge <= MAX_RELATION_BYTES
            && used
                .checked_add(charge)
                .is_some_and(|total| total <= MAX_FRAME_BYTES)
        {
            used += charge;
            message.insert("answer_schema".into(), schema);
        }
    }
    Ok(())
}
/// Whole optional groups (History markers, which are cosmetic) charged in order
/// against the exact envelope the rest of the reply already uses (`used`, as
/// counted by [`encoded_len`]). A group that does not fit is omitted; nothing
/// else in the reply changes. Returns the envelope length with the admitted
/// groups.
pub(crate) fn fit_groups(
    response: &mut Response<Value>,
    owner: &str,
    field: &str,
    groups: Vec<Value>,
    mut used: usize,
) -> Result<usize, crate::protocol::ApiError> {
    let Some(object) = response
        .result
        .as_mut()
        .and_then(|r| r.pointer_mut(owner))
        .and_then(Value::as_object_mut)
    else {
        return Ok(used);
    };
    // The first group adds `,"field":[group]`; each later one adds `,group`.
    let mut opening = usize::from(!object.is_empty()) + encoded_len(field)? + 3;
    let mut admitted = Vec::new();
    for group in groups {
        let charge = opening + encoded_len(&group)?;
        if used
            .checked_add(charge)
            .is_some_and(|total| total <= MAX_FRAME_BYTES)
        {
            used += charge;
            opening = 1;
            admitted.push(group);
        }
    }
    if !admitted.is_empty() {
        object.insert(field.into(), Value::Array(admitted));
    }
    Ok(used)
}

/// Encoded JSON length through the shared counting encoder: no buffer is built.
pub(super) fn encoded_len(
    value: &(impl serde::Serialize + ?Sized),
) -> Result<usize, crate::protocol::ApiError> {
    crate::model::wire_bytes::json_len(value)
        .ok()
        .and_then(|len| usize::try_from(len).ok())
        .ok_or_else(|| {
            crate::protocol::ApiError::new(
                crate::protocol::ErrorCode::InvalidState,
                "History result serialization failed",
            )
        })
}

pub(crate) fn fits_complete<T: serde::Serialize>(
    operation: &str,
    body: &T,
) -> Result<bool, serde_json::Error> {
    Ok(serde_json::to_vec(&Response::success(operation, body))?.len() <= MAX_FRAME_BYTES)
}

pub(super) fn limit_schema(relation: &mut MessageProvenance) {
    if relation.answer_schema.is_some()
        && !crate::model::wire_bytes::json_len(relation)
            .is_ok_and(|len| len <= MAX_RELATION_BYTES as u64)
    {
        relation.answer_schema = None;
    }
}

pub(crate) fn fit_append(
    image: &mut shellboy_protocol::history_reply::SelectedHistoryImage,
    limit: usize,
) -> bool {
    let fits = |image: &shellboy_protocol::history_reply::SelectedHistoryImage| {
        crate::model::wire_bytes::json_len(image).is_ok_and(|len| len <= limit as u64)
    };
    if fits(image) {
        return true;
    }
    image
        .row
        .provenance
        .message
        .as_mut()
        .and_then(|message| message.answer_schema.take())
        .is_some()
        && fits(image)
}

fn valid(value: &Value, relation: &MessageProvenance) -> bool {
    let Some(object) = value.as_object() else {
        return false;
    };
    if object
        .keys()
        .any(|k| !matches!(k.as_str(), "expect_reply" | "reply_to" | "reply_action"))
        || object.values().any(Value::is_null)
    {
        return false;
    }
    if relation.reply_action.is_some() && relation.reply_to.is_none() {
        return false;
    }
    relation
        .reply_to
        .as_deref()
        .is_none_or(|id| !relation.expect_reply && !id.trim().is_empty() && id.len() <= 256)
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn notification_competes_as_whole_field_with_relation_in_exact_envelope() {
        let notification = json!({"kind":"shell_ended","execution_id":"\"\\\u{e9}","state":"exited","exit_code":0});
        let message = json!({"expect_reply":false,"reply_to":"id\"\\"});
        let template = Response::success(
            "op\"\\",
            json!({"provenance":{"kind":"event","message":message,"notification":notification},"text":"body-sentinel","opaque":{"notification":{"secret":"DO_NOT_VISIT"}},"padding":""}),
        );
        let full = serde_json::to_vec(&template).unwrap().len();
        for delta in [-1i64, 0, 1] {
            let mut response = template.clone();
            response.result.as_mut().unwrap()["padding"] =
                Value::String("x".repeat((MAX_FRAME_BYTES as i64 - full as i64 + delta) as usize));
            fit(&mut response, Slots::Body).unwrap();
            let body = response.result.as_ref().unwrap();
            assert!(body["provenance"].get("message").is_some());
            assert_eq!(body["provenance"].get("notification").is_some(), delta <= 0);
            assert_eq!(body["text"], "body-sentinel");
            assert_eq!(body["opaque"], template.result.as_ref().unwrap()["opaque"]);
            assert!(serde_json::to_vec(&response).unwrap().len() <= MAX_FRAME_BYTES);
        }
        let mut page = Response::success("page", json!({"items":[template.result.unwrap()]}));
        fit(&mut page, Slots::Nodes("/items")).unwrap();
        assert!(
            page.result.as_ref().unwrap()["items"][0]["provenance"]
                .get("notification")
                .is_some()
        );
    }
    #[test]
    fn relation_identity_fields_and_utf8_ids_are_strict() {
        for message in [
            json!({"expect_reply":false,"reply_to":"a","reply_node_id":"b"}),
            json!({"expect_reply":true,"reply_to":"a"}),
            json!({"expect_reply":true,"reply_state":"pending","reply_node_id":"b"}),
            json!({"expect_reply":false,"reply_to":null}),
            json!({"expect_reply":true,"reply_action":"accept"}),
            json!({"expect_reply":false,"reply_action":"decline"}),
            json!({"expect_reply":false,"reply_to":"a","reply_action":"other"}),
            json!({"expect_reply":false,"reply_to":"a","reply_action":null}),
            json!({"expect_reply":false,"reply_to":"\u{e9}".repeat(129)}),
        ] {
            let mut response = Response::success(
                "op",
                json!({"provenance":{"kind":"user","message":message},"text":"unchanged"}),
            );
            fit(&mut response, Slots::Body).unwrap();
            assert!(
                response.result.as_ref().unwrap()["provenance"]
                    .get("message")
                    .is_none()
            );
            assert_eq!(response.result.as_ref().unwrap()["text"], "unchanged");
        }
        let mut exact = Response::success(
            "op",
            json!({"provenance":{"message":{"expect_reply":false,"reply_to":"\u{e9}".repeat(128)}}}),
        );
        fit(&mut exact, Slots::Body).unwrap();
        assert!(
            exact.result.as_ref().unwrap()["provenance"]
                .get("message")
                .is_some()
        );
    }
    #[test]
    fn opaque_payload_provenance_is_never_visited() {
        let opaque = json!({"provenance":{"message":{"unknown":"private opaque content"}}});
        let mut response = Response::success(
            "op",
            json!({"provenance":{"message":{"expect_reply":false,"unknown":true}},"content":opaque}),
        );
        let before = serde_json::to_vec(&response.result.as_ref().unwrap()["content"]).unwrap();
        fit(&mut response, Slots::Body).unwrap();
        assert!(
            response.result.as_ref().unwrap()["provenance"]
                .get("message")
                .is_none()
        );
        assert_eq!(
            before,
            serde_json::to_vec(&response.result.as_ref().unwrap()["content"]).unwrap()
        );
        let mut page = Response::success(
            "op",
            json!({"items":[{"provenance":{"message":{"expect_reply":false,"reply_to":"x".repeat(257)}},"content":opaque}]}),
        );
        fit(&mut page, Slots::Nodes("/items")).unwrap();
        assert!(
            page.result.as_ref().unwrap()["items"][0]["provenance"]
                .get("message")
                .is_none()
        );
        assert_eq!(
            before,
            serde_json::to_vec(&page.result.as_ref().unwrap()["items"][0]["content"]).unwrap()
        );
    }
    #[test]
    fn typed_ask_history_fits_the_base_marker_before_the_whole_form() {
        let schema = json!({"type":"object","description":"Quote: \"x\\","properties":{}});
        let mut response = Response::success(
            "op",
            json!({"provenance":{"kind":"user","message":{"expect_reply":true,"answer_schema":schema}},"text":""}),
        );
        let full = serde_json::to_vec(&response).unwrap().len();
        for excess in [0, 1] {
            response.result.as_mut().unwrap()["text"] =
                json!("x".repeat(MAX_FRAME_BYTES - full + excess));
            let mut fitted = response.clone();
            fit(&mut fitted, Slots::Body).unwrap();
            let body = fitted.result.as_ref().unwrap();
            let marker = &body["provenance"]["message"];
            assert_eq!(marker["expect_reply"], true);
            assert_eq!(
                marker.get("answer_schema"),
                if excess == 0 { Some(&schema) } else { None }
            );
            assert_eq!(body["text"], response.result.as_ref().unwrap()["text"]);
            assert!(serde_json::to_vec(&fitted).unwrap().len() <= MAX_FRAME_BYTES);
        }
    }

    #[test]
    fn exact_envelope_escaping_and_optional_property_boundary() {
        let mut response = Response::success(
            "operation\"\\escaped",
            json!({"provenance":{"kind":"user","message":{"expect_reply":false,"reply_to":"id\"\\"}},"padding":""}),
        );
        let message = response.result.as_ref().unwrap()["provenance"]["message"].clone();
        response.result.as_mut().unwrap()["provenance"]
            .as_object_mut()
            .unwrap()
            .remove("message");
        let base = serde_json::to_vec(&response).unwrap().len();
        let charge = serde_json::to_vec(&message).unwrap().len()
            + serde_json::to_vec("message").unwrap().len()
            + 2;
        for delta in [-1i64, 0, 1] {
            let mut value = response.clone();
            value.result.as_mut().unwrap()["padding"] = Value::String(
                "x".repeat((MAX_FRAME_BYTES - base - charge) + delta.max(0) as usize),
            );
            if delta < 0 {
                value.result.as_mut().unwrap()["padding"].as_str().unwrap();
                value.result.as_mut().unwrap()["padding"] =
                    Value::String("x".repeat(MAX_FRAME_BYTES - base - charge - 1));
            }
            value.result.as_mut().unwrap()["provenance"]["message"] = message.clone();
            fit(&mut value, Slots::Body).unwrap();
            assert_eq!(
                value.result.as_ref().unwrap()["provenance"]
                    .get("message")
                    .is_some(),
                delta <= 0
            );
            assert!(serde_json::to_vec(&value).unwrap().len() <= MAX_FRAME_BYTES);
        }
    }
}
