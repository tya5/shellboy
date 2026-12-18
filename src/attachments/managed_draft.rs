//! Managed attachments named by ID in a submitted draft (#718).
//!
//! A client names Core's own managed file by the ID Core returned for it; only
//! this module turns such an ID into a file. Path entries are client-named
//! files (CLI, local terminal) and pass through unchanged.
use super::{AttachmentInput, AttachmentService, storage_error};
use crate::protocol::{ApiError, AttachmentKind, ErrorCode};
use rusqlite::{OptionalExtension, Transaction, params};
use std::path::PathBuf;

/// One attachment of a submitted draft.
#[derive(Clone, Debug)]
pub enum DraftFile {
    /// A file the client names by path.
    Path(AttachmentInput),
    /// Core's managed file, named by its upload ID or saved managed reference ID.
    Managed { id: String, kind: AttachmentKind },
}

impl From<AttachmentInput> for DraftFile {
    fn from(input: AttachmentInput) -> Self {
        Self::Path(input)
    }
}

impl DraftFile {
    /// What the client named, for the request identity.
    pub(crate) fn identity(&self) -> serde_json::Value {
        match self {
            Self::Path(input) => serde_json::json!({"path": input.path, "kind": input.kind}),
            Self::Managed { id, kind } => serde_json::json!({"managed": id, "kind": kind}),
        }
    }
}

fn unknown() -> ApiError {
    ApiError::new(
        ErrorCode::InvalidArgument,
        "Draft attachment ID is not a managed attachment of this owner",
    )
    .hint("Upload the file again with draft.image and name the returned ID")
}
fn other_thread() -> ApiError {
    ApiError::new(
        ErrorCode::InvalidArgument,
        "Managed attachment belongs to another Thread",
    )
}
fn removed() -> ApiError {
    ApiError::new(
        ErrorCode::TargetUnavailable,
        "Managed attachment was removed",
    )
    .hint("Upload the file again with draft.image and name the returned ID")
}

/// Whether `thread` selects a reference to the managed file at `path`.
fn selected_by(tx: &Transaction<'_>, thread: Option<&str>, path: &str) -> rusqlite::Result<bool> {
    let Some(thread) = thread else {
        return Ok(false);
    };
    tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM attachment_selection s JOIN attachment_ref a ON a.id=s.attachment_id WHERE s.thread_id=?1 AND a.absolute_path=?2)",
        params![thread, path],
        |r| r.get(0),
    )
}

/// Core's own file for one managed ID named by a draft submitted to `thread`
/// (`None` for a new Thread), or the refusal.
fn resolve_tx(
    tx: &Transaction<'_>,
    thread: Option<&str>,
    id: &str,
) -> rusqlite::Result<Result<PathBuf, ApiError>> {
    let upload: Option<(String, String, Option<String>)> = tx
        .query_row(
            "SELECT absolute_path,state,attachment_id FROM managed_file WHERE id=?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    if let Some((path, state, bound)) = upload {
        if state != "ready" {
            return Ok(Err(removed()));
        }
        // A fresh upload is unbound; a bound file stays with the Thread
        // that already selects a reference to it.
        if bound.is_some() && !selected_by(tx, thread, &path)? {
            return Ok(Err(other_thread()));
        }
        return Ok(Ok(PathBuf::from(path)));
    }
    let reference: Option<String> = tx
        .query_row(
            "SELECT absolute_path FROM attachment_ref WHERE id=?1 AND ownership='managed_clipboard'",
            [id],
            |r| r.get(0),
        )
        .optional()?;
    let Some(path) = reference else {
        return Ok(Err(unknown()));
    };
    let selected: bool = match thread {
        Some(thread) => tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM attachment_selection WHERE thread_id=?1 AND attachment_id=?2)",
            params![thread, id],
            |r| r.get(0),
        )?,
        None => false,
    };
    if !selected {
        return Ok(Err(other_thread()));
    }
    let ready: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM managed_file WHERE absolute_path=?1 AND state='ready')",
        [&path],
        |r| r.get(0),
    )?;
    Ok(if ready {
        Ok(PathBuf::from(path))
    } else {
        Err(removed())
    })
}

impl AttachmentService {
    /// The one owner of managed draft attachments: each managed ID becomes
    /// Core's own ready file for the target Thread, or the submit is refused.
    /// Path entries pass through. Registration re-checks the managed file in
    /// its commit transaction.
    pub(crate) async fn resolve_draft_files(
        &self,
        thread: Option<&str>,
        files: Vec<DraftFile>,
    ) -> Result<Vec<AttachmentInput>, ApiError> {
        let thread = thread.map(str::to_owned);
        self.database
            .call(move |db| {
                let tx = db.transaction()?;
                let mut resolved = Vec::with_capacity(files.len());
                for file in files {
                    resolved.push(match file {
                        DraftFile::Path(input) => input,
                        DraftFile::Managed { id, kind } => {
                            match resolve_tx(&tx, thread.as_deref(), &id)? {
                                Ok(path) => AttachmentInput { path, kind },
                                Err(refusal) => return Ok(Err(refusal)),
                            }
                        }
                    });
                }
                Ok(Ok(resolved))
            })
            .await
            .map_err(storage_error)?
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::Connection;

    fn db() -> Connection {
        let db = Connection::open_in_memory().unwrap();
        crate::storage::bootstrap_current(&db).unwrap();
        db.execute_batch(
            "INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at) VALUES('a','/','','p','m','now'),('b','/','','p','m','now');
             INSERT INTO managed_file(id,absolute_path,state,created_at) VALUES('upload','/managed/upload.png','ready','now'),('bound','/managed/bound.png','ready','now');
             INSERT INTO managed_file(id,absolute_path,state,created_at,deleted_reason) VALUES('gone','/managed/gone.png','deleted','now','clipboard retention');
             INSERT INTO node(id,kind,created_at) VALUES('request','user','now');
             INSERT INTO attachment_ref(id,source_node_id,absolute_path,input_kind,ownership,created_at) VALUES('ref','request','/managed/bound.png','image','managed_clipboard','now'),('gone-ref','request','/managed/gone.png','image','managed_clipboard','now'),('external','request','/home/notes.txt','file','external','now');
             INSERT INTO attachment_selection(thread_id,attachment_id,state,selected_at,selected_order) VALUES('a','ref','active','now',0),('a','gone-ref','active','now',1),('a','external','active','now',2);
             UPDATE managed_file SET attachment_id='ref' WHERE id='bound';",
        )
        .unwrap();
        db
    }
    fn resolve(db: &mut Connection, thread: Option<&str>, id: &str) -> Result<PathBuf, ApiError> {
        let tx = db.transaction().unwrap();
        resolve_tx(&tx, thread, id).unwrap()
    }

    #[test]
    fn a_managed_id_resolves_to_cores_own_file_for_its_thread() {
        let mut db = db();
        // A fresh upload is unbound: any target, including a new Thread.
        for thread in [Some("a"), Some("b"), None] {
            assert_eq!(
                resolve(&mut db, thread, "upload").unwrap(),
                PathBuf::from("/managed/upload.png")
            );
        }
        // A bound upload and a saved managed reference stay with Thread a.
        assert_eq!(
            resolve(&mut db, Some("a"), "bound").unwrap(),
            PathBuf::from("/managed/bound.png")
        );
        assert_eq!(
            resolve(&mut db, Some("a"), "ref").unwrap(),
            PathBuf::from("/managed/bound.png")
        );
    }

    #[test]
    fn an_unknown_id_is_refused() {
        let mut db = db();
        // An external reference is a path attachment, never a managed ID.
        for id in ["missing", "external"] {
            let refusal = resolve(&mut db, Some("a"), id).unwrap_err();
            assert_eq!(refusal.code, ErrorCode::InvalidArgument);
            assert_eq!(refusal.message, unknown().message);
        }
    }

    #[test]
    fn an_id_owned_by_another_thread_is_refused() {
        let mut db = db();
        for (thread, id) in [
            (Some("b"), "bound"),
            (None, "bound"),
            (Some("b"), "ref"),
            (None, "ref"),
        ] {
            let refusal = resolve(&mut db, thread, id).unwrap_err();
            assert_eq!(refusal.code, ErrorCode::InvalidArgument);
            assert_eq!(refusal.message, other_thread().message);
        }
    }

    #[test]
    fn a_removed_managed_file_is_refused() {
        let mut db = db();
        for id in ["gone", "gone-ref"] {
            let refusal = resolve(&mut db, Some("a"), id).unwrap_err();
            assert_eq!(refusal.code, ErrorCode::TargetUnavailable);
            assert_eq!(refusal.message, removed().message);
        }
    }
}
