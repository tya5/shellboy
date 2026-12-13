//! Transaction-local, bounded descriptions of actual named receipt writes.
use rusqlite::{Connection, params};
use shellboy_protocol::event_reply::{
    NamedRequestChanges, NamedRequestDisposition, NamedRequestFact,
};
use std::collections::BTreeSet;

pub(super) const MAX_NAMED_BYTES: usize = 16 * 1024;
const MAX_PENDING_BYTES: usize = 4 * 1024;
const MAX_FACTS: usize = 64;

pub(crate) struct Effect {
    recipient: String,
    message_id: String,
    disposition: NamedRequestDisposition,
}

impl Effect {
    pub(crate) fn from_saved(
        message: &str,
        saved: &serde_json::Value,
        disposition: NamedRequestDisposition,
    ) -> Option<Self> {
        Self::from_identity(
            message,
            saved["to_human"] == true,
            saved["ask_name"].as_str(),
            disposition,
        )
    }

    pub(crate) fn from_identity(
        message: &str,
        human: bool,
        name: Option<&str>,
        disposition: NamedRequestDisposition,
    ) -> Option<Self> {
        Some(Self {
            recipient: name.filter(|_| human)?.into(),
            message_id: message.into(),
            disposition,
        })
    }
}

#[derive(Clone, Default, Debug)]
pub(crate) struct Batch {
    facts: Vec<NamedRequestFact>,
    recipients: BTreeSet<String>,
    overflow: bool,
}

impl Batch {
    pub(crate) fn record(&mut self, effect: Option<Effect>) {
        let Some(Effect {
            recipient,
            message_id,
            disposition,
        }) = effect
        else {
            return;
        };
        self.recipients.insert(recipient.clone());
        if self.facts.len() == MAX_FACTS {
            self.overflow = true;
            self.facts.clear();
        }
        if !self.overflow {
            self.facts.push(NamedRequestFact {
                recipient,
                message_id,
                disposition,
                row: None,
            });
        }
    }

    pub(super) fn recipients(&self) -> &BTreeSet<String> {
        &self.recipients
    }

    pub(super) fn offer(&self, db: &Connection, recipient: &str) -> Option<NamedRequestChanges> {
        if self.overflow {
            return None;
        }
        let selected: Vec<_> = self
            .facts
            .iter()
            .filter(|fact| fact.recipient == recipient)
            .collect();
        const FIELD_BYTES: usize = "\"named_request_changes\":".len() + 1;
        let envelope = wire_bytes(&NamedRequestChanges {
            gap: false,
            facts: vec![],
        })? + ",\"facts\":[]".len()
            + FIELD_BYTES;
        let mut remaining = MAX_NAMED_BYTES.checked_sub(envelope)?;
        // Reserve every pending fact's full wire allowance before reading any row.
        // Terminal facts are already complete and can be measured as-is.
        for fact in &selected {
            let bytes = if fact.disposition == NamedRequestDisposition::Pending {
                preflight_pending(db, fact)?;
                MAX_PENDING_BYTES
            } else {
                wire_bytes(fact)?
            };
            remaining = remaining.checked_sub(bytes + 1)?;
        }
        let mut facts = Vec::with_capacity(selected.len());
        for mut fact in selected.into_iter().cloned() {
            if fact.disposition == NamedRequestDisposition::Pending {
                fact.row = Some(pending_row(db, &fact)?);
                if wire_bytes(&fact)? > MAX_PENDING_BYTES {
                    return None;
                }
            }
            facts.push(fact);
        }
        let changes = NamedRequestChanges { gap: false, facts };
        (!changes.facts.is_empty() && wire_bytes(&changes)? + FIELD_BYTES <= MAX_NAMED_BYTES)
            .then_some(changes)
    }
}

fn wire_bytes(value: &impl serde::Serialize) -> Option<usize> {
    Some(serde_json::to_vec(value).ok()?.len())
}

const PREDICATE: &str = "r.message_node_id=?1 AND json_extract(r.result_json,'$.to_human')=1 AND json_extract(r.result_json,'$.ask_name')=?2 AND json_extract(r.result_json,'$.reply.state')='pending'";
const SOURCE: &str = "FROM receipt r JOIN node n ON n.id=r.message_node_id";

fn preflight_pending(db: &Connection, fact: &NamedRequestFact) -> Option<()> {
    let source_bytes: i64 = db.query_row(
        &format!("SELECT n.payload_bytes + octet_length(r.result_json) + octet_length(r.sender_json) {SOURCE} WHERE {PREDICATE}"),
        params![fact.message_id, fact.recipient],
        |row| row.get(0),
    ).ok()?;
    (0..=MAX_NAMED_BYTES as i64)
        .contains(&source_bytes)
        .then_some(())
}

fn pending_row(db: &Connection, fact: &NamedRequestFact) -> Option<serde_json::Value> {
    db.query_row(
        &format!(
            "SELECT {} {SOURCE} WHERE {PREDICATE}",
            super::reply::INBOX_COLUMNS
        ),
        params![fact.message_id, fact.recipient],
        |row| super::reply::inbox_row(row).map(|(_, _, row)| row),
    )
    .ok()
}
