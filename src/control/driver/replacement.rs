//! Prove an additive rejected suffix against the last successful request.
use super::*;
use crate::{
    attachments::PreparedAttachments, model::wire_bytes::ItemTag, shared::wire_bytes::Category,
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Deserialize, Serialize, PartialEq, Eq)]
pub(super) struct Cut {
    parameters: String,
    input_items: usize,
    input_hash: String,
}

fn hash(value: &impl Serialize) -> String {
    use sha2::{Digest, Sha256};
    let mut hash = Sha256::new();
    let mut writer = DigestWriter(&mut hash);
    serde_json::to_writer(&mut writer, value).expect("hashing a JSON value cannot fail");
    crate::digest::finish_sha256_hex(hash)
}

struct DigestWriter<'a>(&'a mut sha2::Sha256);
impl std::io::Write for DigestWriter<'_> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        sha2::Digest::update(self.0, bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Cut {
    pub(super) fn for_request(
        snapshot: &Snapshot,
        client: &HttpModelClient,
        request: &Value,
    ) -> Option<Self> {
        let connection = snapshot.clients.connections.get(&snapshot.profile)?;
        // Exclude the prior response ID used only for cache diagnostics.
        let fields = request
            .as_object()?
            .iter()
            .filter(|(key, _)| key.as_str() != "input" && key.as_str() != "prompt_cache_options")
            .collect::<std::collections::BTreeMap<_, _>>();
        let definition =
            crate::config::Connection::serialize(connection, serde_json::value::Serializer).ok()?;
        let parameters = hash(&(
            &snapshot.profile,
            snapshot.profile_revision,
            fields,
            definition,
            client.extra_digest(),
        ));
        let input = request["input"].as_array()?;
        Some(Self {
            parameters,
            input_items: input.len(),
            input_hash: hash(input),
        })
    }
}

pub(super) struct Baseline(Cut);
impl Baseline {
    pub(super) async fn read(control: &Control, thread: &str) -> Result<Option<Self>, ApiError> {
        let thread = thread.to_owned();
        control
            .store
            .database
            .call(move |db| {
                let raw: Option<Option<String>> = db.query_row(
                "SELECT json_extract(input_manifest_json,'$.request_cut') FROM model_attempt
                 WHERE thread_id=?1 AND kind='conversation' AND state='completed'
                 AND json_extract(input_manifest_json,'$.adoption.outcome')='adopted'
                 ORDER BY started_at DESC,rowid DESC LIMIT 1", [&thread], |r| r.get(0),
            ).optional()?;
                Ok(match raw {
                    Some(Some(cut)) => {
                        Some(Self(serde_json::from_str(&cut).map_err(|e| {
                            crate::storage::StorageError::Schema(e.to_string())
                        })?))
                    }
                    _ => None,
                })
            })
            .await
            .map_err(storage_error)
    }

    pub(super) fn candidates(
        &self,
        cut: &Cut,
        request: &Value,
        prepared: &PreparedAttachments,
    ) -> Option<Candidates> {
        let input = request["input"].as_array()?;
        let previous = &self.0;
        let prefix = previous.input_items;
        if cut.parameters != previous.parameters
            || hash(&input.get(..prefix)?) != previous.input_hash
        {
            return None;
        }
        let mut replacements = Vec::new();
        for entry in &prepared.manifest {
            let Some(index) = entry.api_item_index.filter(|index| *index >= prefix) else {
                continue;
            };
            if entry.state != "ready" {
                continue;
            }
            let part = entry.api_content_index?;
            replacements.push((index, part..part + entry.api_content_count, entry.attachment_id.clone(), json!({
                "reason":"provider_request_rejection", "ref":{"attachment_id":entry.attachment_id,"path":entry.path,"filename":entry.path.file_name().map(|v|v.to_string_lossy()),"kind":entry.kind,"bytes":entry.raw_size,"mime":entry.mime_type},
                "retained":false, "read":"Use shellboy attach PATH --kind KIND to send this content as a new attachment.",
            })));
        }
        if replacements.is_empty() {
            return None;
        }
        // Everything other than known attachment payloads is already text or
        // textual tool protocol metadata. Do not project opaque replay items.
        for (index, item) in input.iter().enumerate().skip(prefix) {
            if let Some(parts) = item["content"].as_array() {
                for (part, data) in parts.iter().enumerate() {
                    let text = matches!(
                        data["type"].as_str(),
                        Some("input_text" | "output_text" | "refusal")
                    );
                    if !text
                        && !replacements
                            .iter()
                            .any(|(i, p, _, _)| *i == index && p.contains(&part))
                    {
                        return None;
                    }
                }
            } else if !matches!(
                item["type"].as_str(),
                Some("function_call" | "function_call_output")
            ) || item["type"] == "function_call_output" && !item["output"].is_string()
            {
                return None;
            }
        }
        Some(Candidates {
            original: cut.clone(),
            slots: replacements
                .into_iter()
                .map(|(_, _, id, fact)| (id, fact))
                .collect(),
        })
    }
}

#[derive(Clone)]
pub(super) struct Candidates {
    original: Cut,
    slots: Vec<(String, Value)>,
}

#[derive(Clone)]
pub(super) struct Replacement {
    candidates: Candidates,
    pub(super) notice: Value,
    failed_attempt: String,
}
impl Replacement {
    pub(super) fn new(
        mut candidates: Candidates,
        attempt: &str,
        error: &model::ModelError,
    ) -> Self {
        for (_, fact) in &mut candidates.slots {
            fact["provider_error"] = json!(error.message);
        }
        let notice = json!({"role":"developer","content":[{"type":"input_text","text":format!("Provider rejected the new request content: {}", error.message)}]});
        Self {
            candidates,
            notice,
            failed_attempt: attempt.to_owned(),
        }
    }

    pub(super) fn apply(&self, cut: &Cut, prepared: &mut PreparedAttachments) -> bool {
        if cut != &self.candidates.original {
            return false;
        }
        for (id, fact) in &self.candidates.slots {
            let Some(slot) = prepared
                .placements
                .iter_mut()
                .find(|slot| slot.attachment_id == *id)
            else {
                return false;
            };
            slot.content = vec![crate::omitted_content::render(fact)];
            let Some(manifest) = prepared
                .manifest
                .iter_mut()
                .find(|entry| entry.attachment_id == *id)
            else {
                return false;
            };
            manifest.state = "excluded".into();
        }
        true
    }

    pub(super) fn insert_notice(
        &self,
        request: &mut Value,
        tags: &mut Vec<ItemTag>,
        suffix: usize,
    ) {
        let input = request["input"]
            .as_array_mut()
            .expect("canonical request input array");
        // Persistence places the event after replay, before adoption saves its suffix.
        let index = input.len() - suffix;
        input.insert(index, self.notice.clone());
        tags.insert(index, ItemTag::new(Category::Notice));
    }

    pub(super) fn persist(
        &self,
        tx: &rusqlite::Transaction<'_>,
        snapshot: &Snapshot,
        row: &mut model::request_path::AttemptAdmission,
    ) -> Result<(), crate::storage::StorageError> {
        for (id, fact) in &self.candidates.slots {
            if tx.execute("UPDATE attachment_selection SET state='excluded',reason=?3,protected=0,revision=revision+1 WHERE thread_id=?1 AND attachment_id=?2 AND state='active'",params![snapshot.thread,id,format!("provider_rejection:{}",fact)])? != 1 {
                return Err(ApiError::new(ErrorCode::OperationConflict,"Attachment selection changed before replacement").into());
            }
        }
        history::append_node(
            tx,
            &snapshot.thread,
            &id(),
            Some(&snapshot.turn),
            "event",
            &self.notice,
            &now(),
        )?;
        row.scope.selection_revision =
            history::selection_revision(tx, &snapshot.thread, history::ThreadScope::Live)?;
        row.manifest["replaces_rejected_attempt"] = json!(self.failed_attempt);
        Ok(())
    }
}
