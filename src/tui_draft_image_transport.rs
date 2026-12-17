//! Core transport for managed draft image pins.
use crate::protocol::{
    DRAFT_IMAGE_CHUNK_BYTES, DraftImageAction, DraftImageArgs, DraftImageResult, ErrorCode,
};
use crate::{
    protocol::{ApiError, Command},
    shared::draft::UiAttachment,
};
use base64::{Engine, engine::general_purpose::STANDARD};
async fn call(
    owner: &crate::tui_host::SelectedOwner<'_>,
    draft: &str,
    action: DraftImageAction,
) -> Result<DraftImageResult, ApiError> {
    crate::tui_host::compose_call(
        owner,
        Command::DraftImage(DraftImageArgs {
            instance_id: owner.instance.to_owned(),
            draft_id: draft.to_owned(),
            action,
        }),
        None,
    )
    .await
}

pub(crate) async fn upload(
    owner: &crate::tui_host::SelectedOwner<'_>,
    draft: &str,
    bytes: Vec<u8>,
) -> Result<UiAttachment, ApiError> {
    let invalid_reply =
        || ApiError::new(ErrorCode::ProtocolMismatch, "Invalid draft image response");
    let DraftImageResult::Begun { upload_id } = call(
        owner,
        draft,
        DraftImageAction::Begin {
            encoded_bytes: bytes.len() as u64,
            kind: None,
            filename: None,
        },
    )
    .await?
    else {
        return Err(invalid_reply());
    };
    let mut offset = 0;
    for chunk in bytes.chunks(DRAFT_IMAGE_CHUNK_BYTES) {
        let reply = call(
            owner,
            draft,
            DraftImageAction::Append {
                upload_id: upload_id.clone(),
                offset,
                base64: STANDARD.encode(chunk),
            },
        )
        .await?;
        offset += chunk.len() as u64;
        if reply
            != (DraftImageResult::Appended {
                received_bytes: offset,
            })
        {
            return Err(invalid_reply());
        }
    }
    let DraftImageResult::Committed { attachment } =
        call(owner, draft, DraftImageAction::Commit { upload_id }).await?
    else {
        return Err(invalid_reply());
    };
    Ok(UiAttachment {
        name: attachment
            .path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned()),
        id: attachment.id,
        path: None,
        kind: attachment.kind.as_str().into(),
        state: "ready".into(),
        position: None,
    })
}

pub(crate) async fn release(
    owner: &crate::tui_host::SelectedOwner<'_>,
    draft: &str,
    attachment_id: String,
) -> Result<(), ApiError> {
    call(owner, draft, DraftImageAction::Release { attachment_id })
        .await
        .map(|_| ())
}
