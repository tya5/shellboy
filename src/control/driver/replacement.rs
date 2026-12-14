//! Prove an additive rejected suffix against the last successful request.
use super::*;
use crate::attachments::PreparedAttachments;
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

pub(super) struct Baseline {
    cut: Cut,
    output_nodes: std::collections::HashSet<String>,
}
const LATEST_ADOPTED_CUT: &str = "SELECT json_extract(input_manifest_json,'$.request_cut'), id
    FROM model_attempt INDEXED BY attempts_thread_adopted_cut
    WHERE thread_id=?1 AND kind='conversation' AND state='completed'
      AND json_extract(input_manifest_json,'$.adoption.outcome')='adopted'
    ORDER BY started_at DESC,rowid DESC LIMIT 1";

pub(super) enum ReplacementExecution<T> {
    NotAdmitted,
    Finished(Execution<T>),
}

impl Baseline {
    pub(super) async fn read(
        control: &Control,
        thread: &str,
        cancel: tokio_util::sync::CancellationToken,
    ) -> Result<Option<Self>, ApiError> {
        let thread = thread.to_owned();
        let result = crate::control::db::read_only_with_cancel(&control.store.database, "ReplacementBaseline", Some(cancel.clone()), move |db| {
                let raw: Option<(Option<String>, String)> = db.query_row(LATEST_ADOPTED_CUT, [&thread], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
                Ok(match raw {
                    Some((Some(cut), attempt)) => {
                        let cut = serde_json::from_str(&cut).map_err(|e| crate::storage::StorageError::Schema(e.to_string()))?;
                        let mut query = db.prepare("SELECT DISTINCT node_id FROM output_item WHERE attempt_id=?1 AND node_id IS NOT NULL")?;
                        let output_nodes = query.query_map([attempt], |row| row.get(0))?.collect::<Result<_, _>>()?;
                        Some(Self { cut, output_nodes })
                    }
                    _ => None,
                })
            })
            .await;
        let cancelled = crate::storage::StorageError::ObservationCancelled.into_api_error();
        match result {
            Err(error)
                if cancel.is_cancelled()
                    && error.code == cancelled.code
                    && error.message == cancelled.message =>
            {
                Ok(None)
            }
            result => result,
        }
    }

    pub(super) fn candidates(
        &self,
        cut: &Cut,
        request: &Value,
        prepared: &PreparedAttachments,
        snapshot: &Snapshot,
        has_tail: bool,
    ) -> Option<Candidates> {
        let input = request["input"].as_array()?;
        let previous = &self.cut;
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
        let replay = snapshot.input.as_ref()?;
        let replay_start = input.len().checked_sub(
            replay.items().count() + prepared.sent_suffix.len() + usize::from(has_tail),
        )?;
        let prior_reasoning = replay
            .sourced_items()
            .enumerate()
            .filter_map(|(offset, (node, _, item))| {
                let index = replay_start + offset;
                (index >= prefix
                    && self.output_nodes.contains(node)
                    && (item["type"] == "reasoning" || crate::model::opaque::is_opaque(item)))
                .then_some(index)
            })
            .collect::<Vec<_>>();
        for (index, item) in input.iter().enumerate().skip(prefix) {
            if prior_reasoning.binary_search(&index).is_ok() {
                continue;
            }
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
            previous: previous.clone(),
            slots: replacements
                .into_iter()
                .map(|(_, _, id, fact)| (id, fact))
                .collect(),
        })
    }
}

#[derive(Clone)]
pub(super) struct Candidates {
    previous: Cut,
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
        let notice = json!({"role":"user","content":[crate::omitted_content::render(&json!({
            "reason":"provider_request_rejection", "provider_error": error.message,
        }))]});
        Self {
            candidates,
            notice,
            failed_attempt: attempt.to_owned(),
        }
    }

    pub(super) fn project(&self, prepared: &PreparedAttachments) -> PreparedAttachments {
        prepared.project_rejection(&self.candidates.slots)
    }

    pub(super) fn preserves_prefix(&self, cut: &Cut, request: &Value) -> bool {
        let prior = &self.candidates.previous;
        cut.parameters == prior.parameters
            && request["input"]
                .as_array()
                .and_then(|input| input.get(..prior.input_items))
                .is_some_and(|prefix| hash(&prefix) == prior.input_hash)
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
