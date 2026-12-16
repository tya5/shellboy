//! Canonical human input order; UI markers never enter this representation.
use super::*;

#[derive(Clone, Debug)]
pub(crate) struct DraftContent {
    pub text: String,
    pub positions: Vec<usize>,
}

impl DraftContent {
    pub fn appended(text: String, files: usize) -> Self {
        let positions = vec![text.len(); files];
        Self { text, positions }
    }
    pub fn validate(&self, files: usize) -> Result<(), ApiError> {
        if self.positions.len() != files
            || self.positions.windows(2).any(|p| p[0] > p[1])
            || self
                .positions
                .iter()
                .any(|&p| !self.text.is_char_boundary(p))
        {
            return Err(ApiError::new(
                ErrorCode::InvalidArgument,
                "Draft attachment positions must match files in UTF-8 text order",
            ));
        }
        Ok(())
    }
    /// Every request records its canonical positions, including append-only input.
    pub fn fingerprint_positions(&self, value: &mut Value) {
        value["attachment_positions"] = json!(self.positions);
    }
    /// Allocate final references before the source node is inserted.
    pub fn new_source_elements(&self, files: &[PlannedAttachment]) -> Result<Vec<Value>, ApiError> {
        self.build_elements(files.len(), |index| files[index].source_element(&id()))
    }
    fn build_elements(
        &self,
        count: usize,
        mut part: impl FnMut(usize) -> Value,
    ) -> Result<Vec<Value>, ApiError> {
        self.validate(count)?;
        let mut elements = Vec::new();
        let mut start = 0;
        for (index, &position) in self.positions.iter().enumerate() {
            if start < position {
                elements.push(json!({"type":"input_text","text":self.text[start..position]}));
            }
            elements.push(part(index));
            start = position;
        }
        if start < self.text.len() || elements.is_empty() {
            elements.push(json!({"type":"input_text","text":self.text[start..]}));
        }
        Ok(elements)
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tests {
    use super::*;

    fn file(path: &str) -> PlannedAttachment {
        PlannedAttachment {
            path: path.into(),
            kind: AttachmentKind::File,
            observed_bytes: None,
            content_hash: None,
            managed_id: None,
        }
    }

    #[test]
    fn canonical_elements_keep_unicode_text_and_adjacent_references_in_order() {
        let content = DraftContent {
            text: "前後終".into(),
            positions: vec![0, 3, 3, 6],
        };
        let files = ["first", "a", "b", "c"].map(file);
        let elements = content.new_source_elements(&files).unwrap();
        let order: Vec<_> = elements
            .iter()
            .map(|part| {
                part["path"]
                    .as_str()
                    .or_else(|| part["text"].as_str())
                    .unwrap()
            })
            .collect();
        assert_eq!(order, ["first", "前", "a", "b", "後", "c", "終"]);
        for positions in [vec![1], vec![10], vec![3, 0], vec![]] {
            let files = positions.len().max(1);
            assert!(
                DraftContent {
                    text: "前後".into(),
                    positions
                }
                .validate(files)
                .is_err()
            );
        }
    }

    #[test]
    fn append_fingerprint_includes_positions_and_empty_attachment_has_no_text_part() {
        let mut request = json!({"text":"before after"});
        DraftContent::appended("before after".into(), 2).fingerprint_positions(&mut request);
        assert_eq!(request["attachment_positions"], json!([12, 12]));
        DraftContent {
            text: "before after".into(),
            positions: vec![6, 6],
        }
        .fingerprint_positions(&mut request);
        assert_eq!(request["attachment_positions"], json!([6, 6]));
        let content = DraftContent::appended(String::new(), 1);
        let elements = content.new_source_elements(&[file("test")]).unwrap();
        assert_eq!(elements.len(), 1);
        assert_eq!(elements[0]["type"], "attachment_ref");
        assert!(elements[0]["attachment_id"].as_str().is_some());
        let plain_empty = DraftContent::appended(String::new(), 0)
            .new_source_elements(&[])
            .unwrap();
        assert_eq!(plain_empty.len(), 1);
        assert_eq!(plain_empty[0]["text"], "");
    }
    #[tokio::test]
    async fn ordered_acceptance_replays_same_receipt_and_rejects_position_conflicts() {
        let root = tempfile::tempdir().unwrap();
        let config = root.path().join("config.toml");
        std::fs::write(&config,"default_connection='fixture'\ndefault_model='fixture'\n[connections.fixture]\nbase_url='http://127.0.0.1:9/v1'\n").unwrap();
        let owner = crate::app::DataOwner::start(
            Some(config),
            Some(root.path().join("data")),
            root.path().into(),
        )
        .await
        .unwrap();
        let control = crate::control::Control::new(&owner, root.path().into());
        let operation = format!(
            "{}:ordered-acceptance",
            control.store.operation_epoch.current()
        );
        let args = crate::protocol::ThreadCreateArgs {
            agents: None,
            connection: None,
            cwd: None,
            model: None,
            effort: None,
            parent_thread_id: None,
        };
        let content = DraftContent {
            text: "前後".into(),
            positions: vec![3],
        };
        let files = vec![PlannedAttachment {
            path: root.path().join("a.txt"),
            kind: AttachmentKind::File,
            observed_bytes: Some(1),
            content_hash: None,
            managed_id: None,
        }];
        let first = control
            .store
            .send_draft_content(
                operation.clone(),
                args.clone(),
                None,
                content.clone(),
                files.clone(),
                crate::control::db::DraftSendOptions::default(),
            )
            .await
            .unwrap();
        let replay = control
            .store
            .send_draft_content(
                operation.clone(),
                args.clone(),
                None,
                content,
                files.clone(),
                crate::control::db::DraftSendOptions::default(),
            )
            .await
            .unwrap();
        assert_eq!(first.result, replay.result);
        let conflict = control
            .store
            .send_draft_content(
                operation.clone(),
                args.clone(),
                None,
                DraftContent {
                    text: "前後".into(),
                    positions: vec![0],
                },
                files.clone(),
                crate::control::db::DraftSendOptions::default(),
            )
            .await
            .unwrap_err();
        assert_eq!(conflict.code, ErrorCode::OperationConflict);
        let invalid = control
            .store
            .send_draft_content(
                format!("{}:invalid-order", control.store.operation_epoch.current()),
                args,
                None,
                DraftContent {
                    text: "前後".into(),
                    positions: vec![1],
                },
                files,
                crate::control::db::DraftSendOptions::default(),
            )
            .await
            .unwrap_err();
        assert_eq!(invalid.code, ErrorCode::InvalidArgument);
        let message = first.result["message_id"].as_str().unwrap().to_owned();
        control
            .store
            .database
            .call(move |db| {
                let body: String = db.query_row(
                    "SELECT payload_json FROM node WHERE id=?1",
                    [message],
                    |r| r.get(0),
                )?;
                let payload: Value = serde_json::from_str(&body).unwrap();
                assert_eq!(payload["content"][0]["text"], "前");
                assert_eq!(payload["content"][1]["type"], "attachment_ref");
                assert_eq!(payload["content"][2]["text"], "後");
                Ok(())
            })
            .await
            .unwrap();
        drop(control);
        owner.shutdown().await.unwrap();
    }
}
