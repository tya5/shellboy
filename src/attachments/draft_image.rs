//! Owner-side staging for a single bounded native attachment transfer.
use super::{AttachmentService, ManagedFile};
use crate::protocol::{
    ApiError, DRAFT_IMAGE_CHUNK_BYTES, DraftImageAction, DraftImageArgs, DraftImageResult,
    ErrorCode,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use std::{
    collections::HashMap,
    sync::{Arc, Weak},
    time::Duration,
};
use tokio::{sync::Mutex, time::Instant};
use tokio_util::sync::CancellationToken;

const IDLE: Duration = Duration::from_secs(60);

#[derive(Default)]
pub(crate) struct DraftImages {
    transfer: Option<Transfer>,
    pins: HashMap<String, (String, ManagedFile)>,
}
impl DraftImages {
    pub(crate) fn hand_off(&mut self, draft: &crate::shared::draft::DraftSnapshot) {
        // The committed draft/attachment reference now protects the file from
        // retention. No second runtime pin or client release is needed.
        for attachment in &draft.attachments {
            if self
                .pins
                .get(&attachment.id)
                .is_some_and(|(owner, _)| owner == &draft.draft_id)
            {
                self.pins.remove(&attachment.id);
            }
        }
    }
}

async fn expire_unbound(state: Weak<Mutex<DraftImages>>, id: String, deadline: Instant) {
    tokio::time::sleep_until(deadline).await;
    if let Some(state) = state.upgrade() {
        state.lock().await.pins.remove(&id);
    }
}

struct Transfer {
    id: String,
    draft: String,
    expected: usize,
    filename: Option<String>,
    bytes: Vec<u8>,
    expires: Instant,
    _timer: tokio_util::sync::DropGuard,
}
async fn expire_transfer(
    state: Weak<Mutex<DraftImages>>,
    target: String,
    timer: CancellationToken,
    mut deadline: Instant,
) {
    loop {
        tokio::select! {
            _ = timer.cancelled() => return,
            _ = tokio::time::sleep_until(deadline) => {}
        }
        let Some(state) = state.upgrade() else { return };
        let mut state = state.lock().await;
        let Some(transfer) = state
            .transfer
            .as_ref()
            .filter(|transfer| transfer.id == target)
        else {
            return;
        };
        deadline = transfer.expires;
        if deadline <= Instant::now() {
            state.transfer = None;
            return;
        }
    }
}

fn missing() -> ApiError {
    ApiError::new(
        ErrorCode::TargetUnavailable,
        "Draft image upload is unavailable",
    )
}
impl AttachmentService {
    pub(crate) async fn draft_image(
        &self,
        args: DraftImageArgs,
        stop: CancellationToken,
    ) -> Result<DraftImageResult, ApiError> {
        if args.instance_id != self.instance_id {
            return Err(ApiError::new(
                ErrorCode::ProtocolMismatch,
                "Image upload targets a different owner instance",
            ));
        }
        if matches!(args.action, DraftImageAction::Limits) {
            return Ok(DraftImageResult::Limits {
                request_bytes: self.config.limits.attachment_request_bytes,
            });
        }
        let mut state = self.draft_images.lock().await;
        if state
            .transfer
            .as_ref()
            .is_some_and(|transfer| transfer.expires <= Instant::now())
        {
            state.transfer = None;
        }
        match args.action {
            DraftImageAction::Limits => unreachable!("limits do not touch transfer state"),
            DraftImageAction::Begin {
                encoded_bytes,
                filename,
                ..
            } => {
                let cap = self
                    .config
                    .limits
                    .attachment_file_bytes
                    .min(super::clipboard::MAX_CLIPBOARD_RGBA_BYTES as u64);
                if encoded_bytes == 0 || encoded_bytes > cap {
                    return Err(ApiError::new(
                        ErrorCode::InputLimit,
                        "Encoded attachment exceeds the upload limit",
                    ));
                }
                if state
                    .transfer
                    .as_ref()
                    .is_some_and(|transfer| transfer.draft != args.draft_id)
                {
                    return Err(ApiError::new(
                        ErrorCode::InvalidState,
                        "An attachment upload is already in progress",
                    )
                    .hint("Wait for the other draft's upload to finish or expire, then start a new upload"));
                }
                let upload_id = super::id();
                let timer = stop.child_token();
                let deadline = Instant::now() + IDLE;
                state.transfer = Some(Transfer {
                    id: upload_id.clone(),
                    draft: args.draft_id,
                    expected: encoded_bytes as usize,
                    filename,
                    bytes: Vec::new(),
                    expires: deadline,
                    _timer: timer.clone().drop_guard(),
                });
                tokio::spawn(expire_transfer(
                    Arc::downgrade(&self.draft_images),
                    upload_id.clone(),
                    timer,
                    deadline,
                ));
                Ok(DraftImageResult::Begun { upload_id })
            }
            DraftImageAction::Append {
                upload_id,
                offset,
                base64,
            } => {
                let transfer = state
                    .transfer
                    .as_mut()
                    .filter(|transfer| transfer.id == upload_id && transfer.draft == args.draft_id)
                    .ok_or_else(missing)?;
                let bytes = STANDARD.decode(base64).map_err(|_| {
                    ApiError::new(
                        ErrorCode::InvalidArgument,
                        "Upload chunk is not valid base64",
                    )
                })?;
                if bytes.is_empty()
                    || bytes.len() > DRAFT_IMAGE_CHUNK_BYTES
                    || bytes.len() > transfer.expected - transfer.bytes.len()
                {
                    return Err(ApiError::new(
                        ErrorCode::InputLimit,
                        "Chunk exceeds the upload window",
                    ));
                }
                if offset != transfer.bytes.len() as u64 {
                    return Err(ApiError::new(
                        ErrorCode::OperationConflict,
                        "Chunk offset does not match the upload",
                    ));
                }
                transfer.bytes.extend(bytes);
                transfer.expires = Instant::now() + IDLE;
                Ok(DraftImageResult::Appended {
                    received_bytes: transfer.bytes.len() as u64,
                })
            }
            DraftImageAction::Commit { upload_id } => {
                let transfer = state
                    .transfer
                    .as_ref()
                    .filter(|transfer| transfer.id == upload_id && transfer.draft == args.draft_id)
                    .ok_or_else(missing)?;
                if transfer.bytes.len() != transfer.expected {
                    return Err(ApiError::new(
                        ErrorCode::InvalidState,
                        "Attachment upload is incomplete",
                    ));
                }
                let mut transfer = state.transfer.take().expect("matched transfer");
                let bytes = std::mem::take(&mut transfer.bytes);
                let filename = transfer.filename.take();
                drop(transfer);
                let file = match filename {
                    Some(filename) => self.save_uploaded_file(filename, bytes, stop).await?,
                    None => self.save_uploaded_image(bytes, stop).await?,
                };
                let attachment = crate::protocol::DraftImageAttachment {
                    id: file.id.clone(),
                    path: file.path.clone(),
                    kind: file.kind,
                    display_path: file
                        .path
                        .to_str()
                        .and_then(super::managed_attachment_display_path),
                };
                state.pins.insert(file.id.clone(), (args.draft_id, file));
                // Native IPC opens one connection per command, so closing Commit
                // is not evidence that its caller abandoned the composer.
                tokio::spawn(expire_unbound(
                    Arc::downgrade(&self.draft_images),
                    attachment.id.clone(),
                    Instant::now() + IDLE,
                ));
                Ok(DraftImageResult::Committed { attachment })
            }
            DraftImageAction::Release { attachment_id } => {
                if state
                    .pins
                    .get(&attachment_id)
                    .is_some_and(|(owner, _)| owner != &args.draft_id)
                {
                    return Err(ApiError::new(
                        ErrorCode::TargetUnavailable,
                        "Only an unbound attachment pinned to this draft can be released",
                    ));
                }
                state.pins.remove(&attachment_id);
                Ok(DraftImageResult::Released)
            }
        }
    }

    pub(crate) async fn lock_draft_images(&self) -> tokio::sync::MutexGuard<'_, DraftImages> {
        self.draft_images.lock().await
    }

    pub(crate) async fn clear_draft_images(&self) {
        *self.draft_images.lock().await = DraftImages::default();
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{AttachmentKind, Command};

    #[tokio::test(start_paused = true)]
    #[allow(
        clippy::disallowed_methods,
        clippy::disallowed_types,
        reason = "Sets the upload idle boundary on the paused Tokio clock"
    )]
    async fn native_draft_image_disposes_abandoned_upload_at_idle_deadline() {
        let start = Instant::now();
        let deadline = start + Duration::from_secs(1);
        let timer = CancellationToken::new();
        let id = "upload".to_owned();
        let state = Arc::new(Mutex::new(DraftImages {
            transfer: Some(Transfer {
                id: id.clone(),
                draft: "draft".into(),
                expected: 4,
                filename: None,
                bytes: vec![1, 2],
                expires: deadline,
                _timer: timer.clone().drop_guard(),
            }),
            pins: HashMap::new(),
        }));
        crate::test_watchdog::watchdog(
            "abandoned upload expiration",
            expire_transfer(Arc::downgrade(&state), id, timer, deadline),
        )
        .await
        .unwrap();
        let expired_at = Instant::now();
        assert!(expired_at >= deadline);
        assert!(state.lock().await.transfer.is_none());
    }

    // Synthetic one-pixel files in each format, encoded as for a native upload.
    const IMAGES: [(&str, &str, &str); 4] = [
        (
            "png",
            "image/png",
            concat!(
                "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR42mPgEpEDAABoAD1q9XBbAAAA",
                "AElFTkSuQmCC",
            ),
        ),
        (
            "jpg",
            "image/jpeg",
            concat!(
                "/9j/4AAQSkZJRgABAQAAAQABAAD/2wBDAAgGBgcGBQgHBwcJCQgKDBQNDAsLDBkSEw8UHRofHh0aHBwg",
                "JC4nICIsIxwcKDcpLDAxNDQ0Hyc5PTgyPC4zNDL/2wBDAQkJCQwLDBgNDRgyIRwhMjIyMjIyMjIyMjIy",
                "MjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjL/wAARCAABAAEDASIAAhEBAxEB/8QA",
                "FQABAQAAAAAAAAAAAAAAAAAAAAf/xAAUEAEAAAAAAAAAAAAAAAAAAAAA/8QAFAEBAAAAAAAAAAAAAAAA",
                "AAAAA//EABQRAQAAAAAAAAAAAAAAAAAAAAD/2gAMAwEAAhEDEQA/AIiAYT//2Q==",
            ),
        ),
        (
            "gif",
            "image/gif",
            "R0lGODdhAQABAIEAAAoUHgAAAAAAAAAAACwAAAAAAQABAAAIBAABBAQAOw==",
        ),
        (
            "webp",
            "image/webp",
            "UklGRi4AAABXRUJQVlA4ICIAAABwAQCdASoBAAEAAUAmJZQCdAFAAAD+/DeBV/fU6D4r4AAA",
        ),
    ];

    async fn image_call(
        data: &std::path::Path,
        instance: &str,
        action: DraftImageAction,
    ) -> crate::protocol::Response<serde_json::Value> {
        crate::ipc::call(
            data,
            Command::DraftImage(DraftImageArgs {
                instance_id: instance.into(),
                draft_id: "formats".into(),
                action,
            }),
            None,
            None,
        )
        .await
        .unwrap()
    }

    async fn upload(
        data: &std::path::Path,
        instance: &str,
        base64: String,
        bytes: usize,
        filename: Option<&str>,
    ) -> crate::protocol::Response<serde_json::Value> {
        let begin = image_call(
            data,
            instance,
            DraftImageAction::Begin {
                encoded_bytes: bytes as u64,
                kind: filename.map(|_| AttachmentKind::File),
                filename: filename.map(str::to_owned),
            },
        )
        .await;
        let DraftImageResult::Begun { upload_id } =
            serde_json::from_value(begin.result.unwrap()).unwrap()
        else {
            panic!("expected upload ID");
        };
        let appended = image_call(
            data,
            instance,
            DraftImageAction::Append {
                upload_id: upload_id.clone(),
                offset: 0,
                base64,
            },
        )
        .await;
        assert!(appended.ok, "{:?}", appended.error);
        image_call(data, instance, DraftImageAction::Commit { upload_id }).await
    }

    async fn model_request(listener: tokio::net::TcpListener) -> serde_json::Value {
        use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
        loop {
            let (stream, _) = listener.accept().await.unwrap();
            let mut reader = BufReader::new(stream);
            let mut line = String::new();
            if reader.read_line(&mut line).await.unwrap() == 0 {
                // The client may close an unused connection before issuing a request.
                continue;
            }
            assert!(line.starts_with("POST /v1/responses "), "{line}");
            let mut length = None;
            loop {
                line.clear();
                assert_ne!(reader.read_line(&mut line).await.unwrap(), 0);
                if line == "\r\n" {
                    break;
                }
                if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = Some(value.trim().parse::<usize>().unwrap());
                }
            }
            let mut body = vec![0; length.unwrap()];
            reader.read_exact(&mut body).await.unwrap();
            let reply = r#"{"id":"image-fixture","status":"completed","output":[{"type":"message","role":"assistant","content":[{"type":"output_text","text":"received"}]}]}"#;
            reader.get_mut().write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}", reply.len()).as_bytes()).await.unwrap();
            return serde_json::from_slice(&body).unwrap();
        }
    }

    #[tokio::test]
    async fn native_draft_uploads_reach_model_with_original_bytes() {
        use crate::protocol::{Deliver, DraftSubmitArgs, ThreadCreateArgs};
        use crate::shared::draft::{DraftSnapshot, UiAttachment};

        crate::test_watchdog::watchdog("native draft images reach the model request", async {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let (root, owner, control) = crate::tui_attached_fixture::fixture_at(
                "en",
                &format!("http://{}/v1", listener.local_addr().unwrap()),
            )
            .await;
            let (rpc, receive) = tokio::sync::mpsc::channel(16);
            let server = crate::ipc::LocalServer::bind(&owner, rpc).await.unwrap();
            let dispatcher = tokio::spawn(control.clone().serve(receive));
            let data = root.path().join("data");
            let instance = &control.store.instance_id;
            let mut draft = DraftSnapshot {
                draft_id: "formats".into(),
                revision: 1,
                text: "Inspect these image fixtures: ".into(),
                ..Default::default()
            };
            let filename = "notes -- original.txt";
            let text = b"original text bytes\r\nsecond line\n";
            let uploads = IMAGES
                .map(|(_, _, encoded)| (None, encoded.to_owned()))
                .into_iter()
                .chain([(Some(filename), STANDARD.encode(text))]);
            for (filename, encoded) in uploads {
                let bytes = STANDARD.decode(&encoded).unwrap();
                let committed = upload(&data, instance, encoded, bytes.len(), filename).await;
                assert!(committed.ok, "{:?}", committed.error);
                let DraftImageResult::Committed { attachment } =
                    serde_json::from_value(committed.result.unwrap()).unwrap()
                else {
                    panic!("expected committed upload");
                };
                let kind = if filename.is_some() {
                    AttachmentKind::File
                } else {
                    AttachmentKind::Image
                };
                assert_eq!(attachment.kind, kind);
                assert_eq!(std::fs::read(&attachment.path).unwrap(), bytes);
                draft.attachments.push(UiAttachment {
                    id: attachment.id,
                    path: None,
                    kind: attachment.kind.as_str().into(),
                    state: "ready".into(),
                    position: Some(draft.text.len()),
                });
                draft.text.push_str(shellboy_tui::draft_editor::MARKER);
            }
            draft.cursor = draft.text.len();
            let submit = Command::DraftSubmit(Box::new(DraftSubmitArgs {
                external_send: None,
                thread_id: None,
                expected_thread_revision: None,
                expected_source_message: None,
                create: ThreadCreateArgs {
                    agents: None,
                    connection: None,
                    model: None,
                    effort: None,
                    cwd: None,
                    parent_thread_id: None,
                },
                draft: Box::new(draft),
                deliver: Deliver::Next,
            }));
            let (submitted, body) = tokio::join!(
                crate::ipc::call(&data, submit, None, None),
                model_request(listener)
            );
            let submitted = submitted.unwrap();
            assert!(submitted.ok, "{:?}", submitted.error);
            let parts: Vec<_> = body["input"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|message| message["role"] == "user")
                .filter_map(|message| message["content"].as_array())
                .flatten()
                .collect();
            let images: Vec<_> = parts
                .iter()
                .filter(|part| part["type"] == "input_image")
                .collect();
            assert_eq!(images.len(), IMAGES.len());
            for (image, (_, mime, encoded)) in images.into_iter().zip(IMAGES) {
                let url = image["image_url"].as_str().unwrap();
                let (actual_mime, payload) = url
                    .strip_prefix("data:")
                    .unwrap()
                    .split_once(";base64,")
                    .unwrap();
                assert_eq!(actual_mime, mime);
                assert_eq!(
                    STANDARD.decode(payload).unwrap(),
                    STANDARD.decode(encoded).unwrap()
                );
            }
            let files: Vec<_> = parts
                .iter()
                .filter(|part| part["type"] == "input_file")
                .collect();
            let [file] = files.as_slice() else {
                panic!("expected one model file part");
            };
            assert_eq!(file["filename"], filename);
            let payload = file["file_data"]
                .as_str()
                .unwrap()
                .strip_prefix("data:text/plain;base64,")
                .unwrap();
            assert_eq!(STANDARD.decode(payload).unwrap(), text);
            server.shutdown().await.unwrap();
            control.shutdown().await.unwrap();
            dispatcher.await.unwrap();
            owner.shutdown().await.unwrap();
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn native_draft_uploads_share_managed_retention() {
        let (root, owner, control, server) = crate::tui_attached_fixture::fixture().await;
        control.keep_maintenance_signals_for_test();
        let data = root.path().join("data");
        let instance = &control.store.instance_id;
        let managed = owner.loaded.data_dir.join("managed").join("clipboard");
        let mut attachments = Vec::new();
        let mut total = 0;
        for (extension, _, encoded) in IMAGES {
            let bytes = STANDARD.decode(encoded).unwrap();
            total += bytes.len() as u64;
            let result = upload(&data, instance, encoded.into(), bytes.len(), None).await;
            let DraftImageResult::Committed { attachment } =
                serde_json::from_value(result.result.unwrap()).unwrap()
            else {
                panic!("expected committed image");
            };
            let path = std::path::Path::new(&attachment.path);
            assert_eq!(path, managed.join(format!("{}.{extension}", attachment.id)));
            assert_eq!(std::fs::read(path).unwrap(), bytes);
            attachments.push(attachment);
        }
        let filename = "opaque.bin";
        let bytes = b"\0\xff opaque";
        let result = upload(
            &data,
            instance,
            STANDARD.encode(bytes),
            bytes.len(),
            Some(filename),
        )
        .await;
        let DraftImageResult::Committed { attachment } =
            serde_json::from_value(result.result.unwrap()).unwrap()
        else {
            panic!("file transfer must not sniff opaque bytes");
        };
        assert_eq!(attachment.kind, AttachmentKind::File);
        assert_eq!(std::fs::read(&attachment.path).unwrap(), bytes);
        attachments.push(attachment);
        total += bytes.len() as u64;
        // A pass far beyond the retention window must still respect the upload pins.
        let after_retention = chrono::Utc::now() + chrono::Duration::days(365);
        let retained = control
            .attachments
            .collect_managed(after_retention)
            .await
            .unwrap();
        assert_eq!(retained.protected_bytes, total);
        assert_eq!(retained.remaining_bytes, total);
        assert!(retained.deleted.is_empty());
        for attachment in &attachments {
            let released = image_call(
                &data,
                instance,
                DraftImageAction::Release {
                    attachment_id: attachment.id.clone(),
                },
            )
            .await;
            assert!(released.ok, "{:?}", released.error);
        }
        let mut pins = crate::maintenance::WorkSet::default();
        pins.insert(crate::maintenance::Work::Pins);
        control
            .gc
            .collect_kinds(pins, chrono::Utc::now())
            .await
            .unwrap();
        let reclaimed = control
            .attachments
            .collect_managed(after_retention)
            .await
            .unwrap();
        assert!(reclaimed.failed.is_empty());
        assert_eq!(reclaimed.remaining_bytes, 0);
        assert_eq!(reclaimed.deleted.len(), attachments.len());
        for attachment in attachments {
            assert!(reclaimed.deleted.contains(&attachment.id));
            assert!(!std::path::Path::new(&attachment.path).exists());
        }
        for bytes in [
            b"%PDF-1.7".as_slice(),
            b"RIFF\x00\x00\x00\x00WAVE",
            b"\x89PNG\r\n\x1a\n",
        ] {
            let result = upload(&data, instance, STANDARD.encode(bytes), bytes.len(), None).await;
            assert_eq!(result.error.unwrap().code, ErrorCode::InvalidArgument);
        }
        for (kind, filename) in [
            (Some(AttachmentKind::File), None),
            (Some(AttachmentKind::File), Some("")),
            (Some(AttachmentKind::File), Some("../escape")),
            (Some(AttachmentKind::File), Some("dir\\file")),
            (Some(AttachmentKind::File), Some("report:stream")),
            (Some(AttachmentKind::File), Some("report.")),
            (Some(AttachmentKind::File), Some("report ")),
            (Some(AttachmentKind::File), Some("line\nname")),
            (None, Some("not-for-image.txt")),
        ] {
            // Exercise owner admission without the native client's validation shortcut.
            let result = control
                .request(crate::protocol::Request::new(
                    crate::control::mint_operation_id(&control.store.operation_epoch.current()),
                    Command::DraftImage(DraftImageArgs {
                        instance_id: instance.clone(),
                        draft_id: "formats".into(),
                        action: DraftImageAction::Begin {
                            encoded_bytes: 1,
                            kind,
                            filename: filename.map(str::to_owned),
                        },
                    }),
                ))
                .await;
            assert_eq!(result.error.unwrap().code, ErrorCode::InvalidArgument);
        }
        let limit = control
            .store
            .config
            .limits
            .attachment_file_bytes
            .min(super::super::clipboard::MAX_CLIPBOARD_RGBA_BYTES as u64);
        let result = image_call(
            &data,
            instance,
            DraftImageAction::Begin {
                encoded_bytes: limit + 1,
                kind: Some(AttachmentKind::File),
                filename: Some("oversized.txt".into()),
            },
        )
        .await;
        assert_eq!(result.error.unwrap().code, ErrorCode::InputLimit);
        assert_eq!(std::fs::read_dir(managed).unwrap().count(), 0);
        server.shutdown().await.unwrap();
        control.shutdown().await.unwrap();
        owner.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn native_draft_image_commit_replays_one_pinned_image() {
        let (root, owner, control, server) = crate::tui_attached_fixture::fixture().await;
        // The fixture, not the maintenance worker, consumes the wake permit.
        control.keep_maintenance_signals_for_test();
        let data = root.path().join("data");
        let instance = control.store.instance_id.clone();
        let stale_owner = crate::ipc::call(
            &data,
            Command::DraftImage(DraftImageArgs {
                instance_id: "old".into(),
                draft_id: "draft".into(),
                action: DraftImageAction::Begin {
                    encoded_bytes: 4,
                    kind: None,
                    filename: None,
                },
            }),
            None,
            None,
        )
        .await
        .unwrap();
        assert_eq!(stale_owner.error.unwrap().code, ErrorCode::ProtocolMismatch);
        let call = |draft: &str, action, operation| {
            let command = Command::DraftImage(DraftImageArgs {
                instance_id: instance.clone(),
                draft_id: draft.into(),
                action,
            });
            crate::ipc::call(&data, command, operation, None)
        };
        let png = super::super::clipboard::ClipboardPixels {
            width: 1,
            height: 1,
            rgba: vec![1, 2, 3, 255],
        }
        .encode_png()
        .unwrap();
        let begin = || DraftImageAction::Begin {
            encoded_bytes: png.len() as u64,
            kind: None,
            filename: None,
        };
        let DraftImageResult::Begun {
            upload_id: abandoned,
        } = serde_json::from_value(call("draft", begin(), None).await.unwrap().result.unwrap())
            .unwrap()
        else {
            panic!("expected upload ID")
        };
        let refused = call("other", begin(), None).await.unwrap().error.unwrap();
        assert_eq!(refused.code, ErrorCode::InvalidState);
        assert_eq!(
            refused.hint.as_deref(),
            Some("Wait for the other draft's upload to finish or expire, then start a new upload")
        );
        let DraftImageResult::Begun { upload_id } =
            serde_json::from_value(call("draft", begin(), None).await.unwrap().result.unwrap())
                .unwrap()
        else {
            panic!("expected replacement upload ID")
        };
        assert_ne!(upload_id, abandoned);
        assert_eq!(
            call(
                "draft",
                DraftImageAction::Append {
                    upload_id: abandoned,
                    offset: 0,
                    base64: STANDARD.encode(&png),
                },
                None
            )
            .await
            .unwrap()
            .error
            .unwrap()
            .code,
            ErrorCode::TargetUnavailable
        );
        let append = |offset| DraftImageAction::Append {
            upload_id: upload_id.clone(),
            offset,
            base64: STANDARD.encode(&png),
        };
        assert_eq!(
            call("other", append(0), None)
                .await
                .unwrap()
                .error
                .unwrap()
                .code,
            ErrorCode::TargetUnavailable
        );
        assert_eq!(
            call("draft", append(1), None)
                .await
                .unwrap()
                .error
                .unwrap()
                .code,
            ErrorCode::OperationConflict
        );
        assert!(call("draft", append(0), None).await.unwrap().ok);
        let op = format!("{}:upload", control.store.operation_epoch.current());
        let commit = || DraftImageAction::Commit {
            upload_id: upload_id.clone(),
        };
        let accepted = call("draft", commit(), Some(op.clone()))
            .await
            .unwrap()
            .result
            .unwrap();
        assert_eq!(
            call("draft", commit(), Some(op)).await.unwrap().result,
            Some(accepted.clone())
        );
        let DraftImageResult::Committed { attachment } = serde_json::from_value(accepted).unwrap()
        else {
            panic!("expected committed image")
        };
        assert_eq!(std::fs::read(&attachment.path).unwrap(), png);
        let wire_path = attachment.path.to_str().unwrap().to_owned();
        #[cfg(windows)]
        assert_eq!(
            attachment.display_path.as_deref(),
            Some(wire_path.strip_prefix(r"\\?\").unwrap())
        );
        #[cfg(not(windows))]
        assert_eq!(attachment.display_path, None);
        let pinned = control.attachments.draft_images.lock().await;
        assert_eq!(pinned.pins.len(), 1);
        assert!(pinned.pins.contains_key(&attachment.id));
        drop(pinned);
        assert_eq!(
            call(
                "other",
                DraftImageAction::Release {
                    attachment_id: attachment.id.clone(),
                },
                None
            )
            .await
            .unwrap()
            .error
            .unwrap()
            .code,
            ErrorCode::TargetUnavailable
        );
        assert!(
            control
                .attachments
                .draft_images
                .lock()
                .await
                .pins
                .contains_key(&attachment.id)
        );
        use crate::protocol::{DraftSaveArgs, ThreadCreateArgs};
        let native = |command| crate::ipc::call(&data, command, None, None);
        let created = native(Command::ThreadCreate(ThreadCreateArgs {
            connection: None,
            cwd: None,
            agents: None,
            model: None,
            effort: None,
            parent_thread_id: None,
        }))
        .await
        .unwrap()
        .result
        .unwrap();
        let thread_id = created["thread_id"].as_str().unwrap().to_owned();
        let mut save = DraftSaveArgs {
            expected_source_message: None,
            expected_thread_revision: None,
            thread_id: thread_id.clone(),
            draft: Box::new(crate::shared::draft::DraftSnapshot {
                draft_id: "draft".into(),
                revision: 2,
                attachments: vec![crate::shared::draft::UiAttachment {
                    id: attachment.id.clone(),
                    path: None,
                    kind: "image".into(),
                    state: "ready".into(),
                    position: None,
                }],
                ..Default::default()
            }),
            anchor: Default::default(),
            follow_tail: true,
        };
        let signals = control.store.database.signals();
        signals.take_seen();
        assert!(native(Command::DraftSave(save.clone())).await.unwrap().ok);
        crate::test_watchdog::watchdog(
            "upload runtime pin lease ends after durable adoption",
            async {
                while !signals.take_seen().contains(crate::maintenance::Work::Pins) {
                    signals.changed().await;
                }
            },
        )
        .await
        .unwrap();
        // The pass that mark wakes releases the pin row.
        let mut pins = crate::maintenance::WorkSet::default();
        pins.insert(crate::maintenance::Work::Pins);
        control
            .gc
            .collect_kinds(pins, chrono::Utc::now())
            .await
            .unwrap();
        assert!(
            control
                .attachments
                .draft_images
                .lock()
                .await
                .pins
                .is_empty()
        );
        let protected = || {
            let id = attachment.id.clone();
            control.store.database.call(move |db| {
                let mut stmt = db.prepare(super::super::MANAGED_PAGE)?;
                let rows = stmt.query_map(rusqlite::params!["ready", "", "", 100], |row| {
                    Ok((row.get::<_, String>(0)?, row.get::<_, bool>(5)?))
                })?;
                for row in rows {
                    let (candidate, protected) = row?;
                    if candidate == id {
                        return Ok(protected);
                    }
                }
                panic!("uploaded image must be in the managed retention page");
            })
        };
        save.draft.attachments.clear();
        save.draft.revision = 1;
        assert_eq!(
            native(Command::DraftSave(save.clone()))
                .await
                .unwrap()
                .error
                .unwrap()
                .code,
            ErrorCode::OperationConflict
        );
        assert!(protected().await.unwrap());
        save.draft.revision = 3;
        assert!(native(Command::DraftSave(save)).await.unwrap().ok);
        assert!(!protected().await.unwrap());

        let added = native(Command::AttachmentAdd(crate::protocol::AttachmentAddArgs {
            thread_id: Some(thread_id.clone()),
            paths: vec![wire_path.clone()],
            kind: crate::protocol::AttachmentKind::Image,
        }))
        .await
        .unwrap()
        .result
        .unwrap();
        let listed = native(Command::AttachmentList(
            crate::protocol::AttachmentListArgs {
                thread_id: Some(thread_id),
                attachment_ids: None,
                limit: 50,
                cursor: None,
            },
        ))
        .await
        .unwrap()
        .result
        .unwrap();
        for row in [&added[0], &listed["items"][0]] {
            assert_eq!(row["managed"], true);
            assert_eq!(row["path"], wire_path);
            assert_eq!(
                row.get("display_path").and_then(serde_json::Value::as_str),
                attachment.display_path.as_deref()
            );
        }
        assert!(protected().await.unwrap());
        server.shutdown().await.unwrap();
        control.shutdown().await.unwrap();
        owner.shutdown().await.unwrap();
    }
}
