//! Transaction-local, bounded descriptions of actual named receipt writes.
use rusqlite::{Connection, OptionalExtension, params};
use shellboy_protocol::event_reply::{
    NamedRequestChanges, NamedRequestDisposition, NamedRequestFact,
};
use std::collections::BTreeSet;

pub(super) const MAX_NAMED_BYTES: usize = 16 * 1024;
const MAX_PENDING_BYTES: usize = 4 * 1024;
const MAX_FACTS: usize = 64;
const MAX_WRITER_RECEIPTS: usize = 128;

#[derive(Clone, Default, Debug)]
pub(crate) struct Batch {
    facts: Vec<NamedRequestFact>,
    recipients: BTreeSet<String>,
    overflow: bool,
}

impl Batch {
    pub(crate) fn changed(
        &mut self,
        db: &Connection,
        message: &str,
        disposition: NamedRequestDisposition,
    ) -> rusqlite::Result<()> {
        let recipient: Option<String> = db.query_row(
            "SELECT json_extract(result_json,'$.ask_name') FROM receipt WHERE message_node_id=?1 AND json_extract(result_json,'$.to_human')=1 AND json_type(result_json,'$.ask_name')='text' AND json_extract(result_json,'$.reply.state')=?2",
            params![message, disposition.as_str()],
            |row| row.get(0),
        ).optional()?;
        if let Some(recipient) = recipient {
            self.recipients.insert(recipient.clone());
            assert!(
                self.recipients.len() <= MAX_WRITER_RECEIPTS,
                "bounded receipt writer"
            );
            if self.facts.len() >= MAX_FACTS {
                self.overflow = true;
            } else {
                self.facts.push(NamedRequestFact {
                    recipient,
                    message_id: message.to_owned(),
                    disposition,
                    row: None,
                });
            }
        }
        Ok(())
    }

    pub(super) fn recipients(&self) -> &BTreeSet<String> {
        &self.recipients
    }

    pub(super) fn offer(&self, db: &Connection, recipient: &str) -> Option<NamedRequestChanges> {
        if self.overflow {
            return None;
        }
        let mut facts = Vec::new();
        let mut remaining = MAX_NAMED_BYTES - 64; // field, envelope, and delimiters
        for fact in self.facts.iter().filter(|fact| fact.recipient == recipient) {
            let mut fact = fact.clone();
            if fact.disposition == NamedRequestDisposition::Pending {
                fact.row = Some(pending_row(db, &fact)?);
            }
            let bytes = serde_json::to_vec(&fact).ok()?.len();
            if fact.row.is_some() && bytes > MAX_PENDING_BYTES {
                return None;
            }
            remaining = remaining.checked_sub(bytes + 1)?;
            facts.push(fact);
        }
        (!facts.is_empty()).then_some(NamedRequestChanges { gap: false, facts })
    }
}

fn pending_row(db: &Connection, fact: &NamedRequestFact) -> Option<serde_json::Value> {
    const PREDICATE: &str = "r.message_node_id=?1 AND json_extract(r.result_json,'$.to_human')=1 AND json_extract(r.result_json,'$.ask_name')=?2 AND json_extract(r.result_json,'$.reply.state')='pending'";
    const SOURCE: &str = "FROM receipt r JOIN node n ON n.id=r.message_node_id";
    // Bound the input before deserializing; confirm the encoded fact separately.
    let source_bytes: i64 = db.query_row(
        &format!("SELECT n.payload_bytes + octet_length(r.result_json) + octet_length(r.sender_json) {SOURCE} WHERE {PREDICATE}"),
        params![fact.message_id, fact.recipient],
        |row| row.get(0),
    ).ok()?;
    if !(0..=MAX_NAMED_BYTES as i64).contains(&source_bytes) {
        return None;
    }
    db.query_row(
        &format!(
            "SELECT {} {SOURCE} WHERE {PREDICATE}",
            super::reply::INBOX_COLUMNS
        ),
        params![fact.message_id, fact.recipient],
        |row| super::reply::inbox_row(row, true).map(|(_, _, row)| row),
    )
    .ok()
}
