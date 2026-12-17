//! The saved Draft and view-anchor shapes with the owner's rules for decoding
//! and validating them. Owner modules and the terminal client both import this
//! module; it knows neither.
use crate::shared::draft::{DraftSnapshot, UiAttachment};
use crate::{
    attachments::DraftContent,
    protocol::{ApiError, ErrorCode},
};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

pub(crate) use shellboy_protocol::draft::MARKER;
fn invalid() -> ApiError {
    ApiError::new(
        ErrorCode::InvalidArgument,
        "Draft attachment positions or source elements are inconsistent; retain the draft and inspect its source",
    )
}
/// A saved attachment reference as a draft entry: an external file keeps its
/// path; a managed file is named by its reference ID and shows its file name.
pub(crate) fn saved_attachment(
    id: String,
    absolute_path: String,
    managed: bool,
    kind: String,
    state: String,
) -> UiAttachment {
    let path = std::path::PathBuf::from(absolute_path);
    let (path, name) = if managed {
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned());
        (None, name)
    } else {
        (Some(path), None)
    };
    UiAttachment {
        id,
        path,
        name,
        kind,
        state,
        position: None,
    }
}

pub(crate) fn submission_input(
    draft: &DraftSnapshot,
) -> Result<
    (
        crate::attachments::DraftContent,
        Vec<crate::attachments::DraftFile>,
    ),
    ApiError,
> {
    let (content, ordered) = decode(&draft.text, draft.attachments.clone())?;
    let files = ordered
        .into_iter()
        .map(|attachment| {
            let kind =
                crate::protocol::AttachmentKind::parse(&attachment.kind).ok_or_else(|| {
                    ApiError::new(ErrorCode::InvalidArgument, "Unknown draft attachment kind")
                })?;
            // Without a path the ID names Core's managed file (#718).
            Ok(match attachment.path {
                Some(path) => {
                    crate::attachments::DraftFile::Path(crate::attachments::AttachmentInput {
                        path,
                        kind,
                    })
                }
                None => crate::attachments::DraftFile::Managed {
                    id: attachment.id,
                    kind,
                },
            })
        })
        .collect::<Result<Vec<_>, ApiError>>()?;
    Ok((content, files))
}

pub(crate) fn decode(
    text: &str,
    mut attachments: Vec<UiAttachment>,
) -> Result<(DraftContent, Vec<UiAttachment>), ApiError> {
    let mut ids = HashSet::new();
    let mut positions = HashSet::new();
    for a in &attachments {
        if !ids.insert(&a.id) {
            return Err(invalid());
        }
        let p = a.position.ok_or_else(invalid)?;
        if !text.is_char_boundary(p) || !text[p..].starts_with(MARKER) || !positions.insert(p) {
            return Err(invalid());
        }
    }
    attachments.sort_by_key(|a| a.position.expect("validated marker position"));
    let mut plain = String::new();
    let mut source = 0;
    let mut offsets = Vec::new();
    for a in &attachments {
        let position = a.position.expect("validated marker position");
        plain.push_str(&text[source..position]);
        offsets.push(plain.len());
        source = position + MARKER.len();
    }
    plain.push_str(&text[source..]);
    let content = DraftContent {
        text: plain,
        positions: offsets,
    };
    content.validate(attachments.len())?;
    Ok((content, attachments))
}

/// Rebuild from the source's ordered references, never SQL ID order or text flattening.
pub(crate) fn restore(
    payload: &Value,
    attachments: Vec<UiAttachment>,
    selected_only: bool,
) -> Result<(String, Vec<UiAttachment>), ApiError> {
    let count = attachments.len();
    let mut records: HashMap<_, _> = attachments.into_iter().map(|a| (a.id.clone(), a)).collect();
    if records.len() != count {
        return Err(invalid());
    }
    if let Some(text) = payload.get("content").and_then(Value::as_str) {
        if !records.is_empty() {
            return Err(invalid());
        }
        return Ok((text.into(), Vec::new()));
    }
    let elements = payload
        .get("content")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let mut text = String::new();
    let mut ordered = Vec::new();
    for element in elements {
        match element.get("type").and_then(Value::as_str) {
            Some("input_text") => text.push_str(
                element
                    .get("text")
                    .and_then(Value::as_str)
                    .ok_or_else(invalid)?,
            ),
            Some("attachment_ref") => {
                let id = element
                    .get("attachment_id")
                    .and_then(Value::as_str)
                    .ok_or_else(invalid)?;
                let mut attachment = records.remove(id).ok_or_else(invalid)?;
                if selected_only && attachment.state != "active" {
                    continue;
                }
                attachment.position = Some(text.len());
                text.push_str(MARKER);
                ordered.push(attachment);
            }
            _ => return Err(invalid()),
        }
    }
    if !records.is_empty() {
        return Err(invalid());
    }
    Ok((text, ordered))
}

pub(crate) fn validate_positions(snapshot: &DraftSnapshot, limit: u64) -> Result<(), ApiError> {
    if snapshot.text.len() as u64 > limit {
        return Err(ApiError::new(
            ErrorCode::InputLimit,
            "Draft exceeds the current input budget",
        ));
    }
    if snapshot.cursor > snapshot.text.len()
        || !snapshot.text.is_char_boundary(snapshot.cursor)
        || snapshot.folds.iter().any(|fold| {
            fold.start > fold.end
                || fold.end > snapshot.text.len()
                || !snapshot.text.is_char_boundary(fold.start)
                || !snapshot.text.is_char_boundary(fold.end)
        })
    {
        return Err(ApiError::new(
            ErrorCode::InvalidState,
            "Saved draft positions are malformed",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn attachment(id: &str, position: Option<usize>) -> UiAttachment {
        UiAttachment {
            name: None,
            id: id.into(),
            path: Some(format!("/{id}.png").into()),
            kind: "image".into(),
            state: "active".into(),
            position,
        }
    }

    #[test]
    fn marker_is_owned_by_id_position_and_literal_unicode_stays_plain_text() {
        let text = format!("literal {MARKER} 前{MARKER}後");
        let at = format!("literal {MARKER} 前").len();
        let attachments = vec![attachment("a", Some(at))];
        let (content, ordered) = decode(&text, attachments.clone()).unwrap();
        assert_eq!(content.text, format!("literal {MARKER} 前後"));
        assert_eq!(content.positions, [at]);
        assert_eq!(
            ordered.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(),
            ["a"]
        );
        let draft = DraftSnapshot {
            text,
            attachments,
            cursor: at,
            ..DraftSnapshot::default()
        };
        let saved = serde_json::to_string(&draft).unwrap();
        let restored: DraftSnapshot = serde_json::from_str(&saved).unwrap();
        assert_eq!(draft, restored);
        assert_eq!(
            decode(&restored.text, restored.attachments).unwrap().0.text,
            content.text
        );
        assert!(decode("前", vec![attachment("a", Some(1))]).is_err());
        assert!(
            decode(
                MARKER,
                vec![attachment("a", Some(0)), attachment("b", Some(0))]
            )
            .is_err()
        );
        assert!(decode("normal", vec![attachment("a", Some(0))]).is_err());
        assert!(
            serde_json::from_value::<UiAttachment>(json!({
                "id":"old","path":"/old","kind":"file","state":"ready"
            }))
            .is_err(),
            "a missing position is not silently appended"
        );
        let pending: UiAttachment = serde_json::from_value(json!({
            "id":"pending","path":"/pending","kind":"file","state":"ready","position":null
        }))
        .unwrap();
        assert!(
            pending.position.is_none(),
            "unpositioned metadata is valid before marker placement"
        );
        assert!(
            decode("text", vec![pending]).is_err(),
            "sending requires owned markers"
        );
    }
    #[test]
    fn restore_uses_canonical_source_order_and_drops_only_explicitly_unselected_refs() {
        let payload = json!({"role":"user","content":[
            {"type":"input_text","text":format!("前{MARKER}")},
            {"type":"attachment_ref","attachment_id":"b"},
            {"type":"input_text","text":"中"},
            {"type":"attachment_ref","attachment_id":"a"},
            {"type":"input_text","text":"後"}
        ]});
        let records = vec![attachment("a", None), attachment("b", None)];
        let (text, ordered) = restore(&payload, records.clone(), false).unwrap();
        let (content, ordered) = decode(&text, ordered).unwrap();
        assert_eq!(content.text, format!("前{MARKER}中後"));
        assert_eq!(
            content.positions,
            [format!("前{MARKER}").len(), format!("前{MARKER}中").len()]
        );
        assert_eq!(
            ordered.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(),
            ["b", "a"]
        );
        let mut selected = records.clone();
        selected[0].state = "excluded".into();
        assert_eq!(
            restore(&payload, selected, true)
                .unwrap()
                .1
                .iter()
                .map(|a| a.id.as_str())
                .collect::<Vec<_>>(),
            ["b"]
        );
        assert!(restore(&payload, vec![attachment("b", None)], false).is_err());
        assert!(
            restore(
                &payload,
                vec![attachment("b", None), attachment("b", None)],
                false
            )
            .is_err()
        );
    }

    #[test]
    fn a_saved_managed_reference_shows_its_file_name_and_hides_its_path() {
        let managed = saved_attachment(
            "ref".into(),
            "/data/managed/clipboard.png".into(),
            true,
            "image".into(),
            "active".into(),
        );
        assert_eq!(managed.path, None);
        assert_eq!(managed.name.as_deref(), Some("clipboard.png"));
        let external = saved_attachment(
            "ext".into(),
            "/home/notes.txt".into(),
            false,
            "file".into(),
            "active".into(),
        );
        assert_eq!(external.path, Some("/home/notes.txt".into()));
        assert_eq!(external.name, None);
    }
}
