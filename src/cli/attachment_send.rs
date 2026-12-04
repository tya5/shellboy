use super::{MessageSendOptions, read_text, resolve_conversation_ids};
use crate::{
    attachments::{ImageFormat, clipboard::MAX_CLIPBOARD_RGBA_BYTES},
    ipc,
    protocol::{
        ApiError, AttachmentKind, Command, DRAFT_IMAGE_CHUNK_BYTES, DraftExternalSend,
        DraftImageAction, DraftImageArgs, DraftImageResult, DraftSubmitArgs, ErrorCode, Origin,
        Response, ThreadCreateArgs, Validate, sender::validate_sender_label,
    },
};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::Deserialize;
use serde_json::Value;
use shellboy_protocol::draft::{DraftSnapshot, MARKER, UiAttachment};
use std::{io::Cursor, path::Path};
use tokio::io::{AsyncRead, AsyncReadExt};

const STDIN_LIMIT: usize = MAX_CLIPBOARD_RGBA_BYTES.div_ceil(3) * 4 + 1024 * 1024;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct InlineAttachment<'a> {
    name: String,
    media_type: String,
    #[serde(borrow)]
    data: std::borrow::Cow<'a, str>,
}

struct Transfer<'a> {
    data_dir: &'a Path,
    instance: &'a str,
    draft_id: &'a str,
}

fn invalid(message: &str) -> ApiError {
    ApiError::new(ErrorCode::InvalidArgument, message)
}

fn read_failed() -> ApiError {
    ApiError::new(ErrorCode::IoFailed, "Cannot read local attachment input")
}

fn invalid_reply() -> ApiError {
    ApiError::new(
        ErrorCode::ProtocolMismatch,
        "Invalid draft attachment response",
    )
}

impl Transfer<'_> {
    async fn call(&self, action: DraftImageAction) -> Result<DraftImageResult, ApiError> {
        let reply = ipc::call_selected(
            self.data_dir,
            self.instance,
            Command::DraftImage(DraftImageArgs {
                instance_id: self.instance.into(),
                draft_id: self.draft_id.into(),
                action,
            }),
            None,
            None,
        )
        .await?;
        if !reply.ok {
            return Err(reply.error.unwrap_or_else(invalid_reply));
        }
        serde_json::from_value(reply.result.ok_or_else(invalid_reply)?).map_err(|_| invalid_reply())
    }

    async fn upload(
        &self,
        name: String,
        image: bool,
        size: u64,
        mut input: impl AsyncRead + Unpin,
    ) -> Result<UiAttachment, ApiError> {
        let kind = if image {
            AttachmentKind::Image
        } else {
            AttachmentKind::File
        };
        let DraftImageResult::Begun { upload_id } = self
            .call(DraftImageAction::Begin {
                encoded_bytes: size,
                kind: Some(kind),
                filename: (!image).then_some(name),
            })
            .await?
        else {
            return Err(invalid_reply());
        };
        let mut buffer = vec![0; (DRAFT_IMAGE_CHUNK_BYTES as u64).min(size) as usize];
        let mut offset = 0;
        while offset < size {
            let count = (size - offset).min(buffer.len() as u64) as usize;
            let chunk = &mut buffer[..count];
            input.read_exact(chunk).await.map_err(|_| read_failed())?;
            let reply = self
                .call(DraftImageAction::Append {
                    upload_id: upload_id.clone(),
                    offset,
                    base64: STANDARD.encode(chunk),
                })
                .await?;
            offset += count as u64;
            if reply
                != (DraftImageResult::Appended {
                    received_bytes: offset,
                })
            {
                return Err(invalid_reply());
            }
        }
        if input.read(&mut [0]).await.map_err(|_| read_failed())? != 0 {
            return Err(invalid("Attachment size changed during transfer"));
        }
        let DraftImageResult::Committed { attachment } =
            self.call(DraftImageAction::Commit { upload_id }).await?
        else {
            return Err(invalid_reply());
        };
        Ok(UiAttachment {
            id: attachment.id,
            path: attachment.path,
            kind: attachment.kind.as_str().into(),
            state: "ready".into(),
            position: None,
        })
    }

    async fn file(&self, path: &Path) -> Result<UiAttachment, ApiError> {
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| invalid("Attachment requires a UTF-8 filename"))?;
        if !tokio::fs::metadata(path)
            .await
            .map_err(|_| read_failed())?
            .is_file()
        {
            return Err(invalid("Attachment input must be a regular file"));
        }
        let mut options = tokio::fs::OpenOptions::new();
        options.read(true);
        #[cfg(unix)]
        options.custom_flags(libc::O_NONBLOCK);
        let mut file = options.open(path).await.map_err(|_| read_failed())?;
        let metadata = file.metadata().await.map_err(|_| read_failed())?;
        if !metadata.is_file() {
            return Err(invalid("Attachment input must be a regular file"));
        }
        let mut prefix = [0; 12];
        let len = metadata.len().min(prefix.len() as u64) as usize;
        let prefix = &mut prefix[..len];
        file.read_exact(prefix).await.map_err(|_| read_failed())?;
        let image = ImageFormat::sniff(prefix).is_some()
            || path
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| {
                    ["png", "jpg", "jpeg", "gif", "webp"]
                        .iter()
                        .any(|candidate| ext.eq_ignore_ascii_case(candidate))
                });
        self.upload(
            name.into(),
            image,
            metadata.len(),
            Cursor::new(prefix).chain(file),
        )
        .await
    }
}

pub async fn send_with_attachments(
    options: MessageSendOptions,
    data_dir: &Path,
    origin: Option<&Origin>,
    operation_id: Option<String>,
) -> Result<Response<Value>, ApiError> {
    send_with_input(
        options,
        data_dir,
        origin,
        operation_id,
        &mut tokio::io::stdin(),
    )
    .await
}

async fn send_with_input(
    options: MessageSendOptions,
    data_dir: &Path,
    origin: Option<&Origin>,
    operation_id: Option<String>,
    stdin: &mut (impl AsyncRead + Unpin),
) -> Result<Response<Value>, ApiError> {
    if origin.is_some() {
        return Err(invalid(
            "Attachment input is external CLI only; model Origin is not supported by native draft transfer (#586)",
        ));
    }
    validate_sender_label(options.sender_label.as_deref())?;
    let mut thread_id = options.thread_id;
    if thread_id.as_deref().is_none_or(str::is_empty) {
        return Err(invalid("Attachment input requires --thread"));
    }
    let text = read_text(options.text, stdin).await?;
    let mut inline = Vec::new();
    let records = if options.attachments_stdin {
        stdin
            .take(STDIN_LIMIT as u64 + 1)
            .read_to_end(&mut inline)
            .await
            .map_err(|_| read_failed())?;
        if inline.len() > STDIN_LIMIT {
            return Err(ApiError::new(
                ErrorCode::InputLimit,
                "Attachment JSON exceeds the CLI byte limit",
            ));
        }
        let records: Vec<InlineAttachment<'_>> = serde_json::from_slice(&inline).map_err(|_| {
            invalid("Expected an attachment JSON array with name, media_type and base64 data")
        })?;
        if records.is_empty() {
            return Err(invalid(
                "Attachment JSON must contain at least one attachment",
            ));
        }
        records
    } else {
        Vec::new()
    };
    let endpoint = ipc::read_endpoint(data_dir).await?;
    resolve_conversation_ids(data_dir, None, &mut thread_id, &mut None).await?;
    let mut draft = DraftSnapshot {
        text,
        ..Default::default()
    };
    let draft_id = draft.draft_id.clone();
    let transfer = Transfer {
        data_dir,
        instance: &endpoint.instance_id,
        draft_id: &draft_id,
    };
    let upload = async {
        for path in &options.attach_file {
            add(&mut draft, transfer.file(path).await?);
        }
        for item in records {
            if !crate::attachments::valid_upload_filename(&item.name)
                || !item.media_type.contains('/')
            {
                return Err(invalid(
                    "Each attachment requires a valid filename and media type",
                ));
            }
            let bytes = STANDARD
                .decode(item.data.as_bytes())
                .map_err(|_| invalid("Invalid attachment base64"))?;
            let image = item
                .media_type
                .get(..6)
                .is_some_and(|prefix| prefix.eq_ignore_ascii_case("image/"));
            add(
                &mut draft,
                transfer
                    .upload(item.name, image, bytes.len() as u64, Cursor::new(bytes))
                    .await?,
            );
        }
        Ok(())
    }
    .await;
    if let Err(error) = upload {
        for attachment in draft.attachments {
            let _ = transfer
                .call(DraftImageAction::Release {
                    attachment_id: attachment.id,
                })
                .await;
        }
        return Err(error);
    }
    draft.cursor = draft.text.len();
    let pins: Vec<_> = draft
        .attachments
        .iter()
        .map(|attachment| attachment.id.clone())
        .collect();
    let command = Command::DraftSubmit(Box::new(DraftSubmitArgs {
        external_send: Some(DraftExternalSend {
            sender_label: options.sender_label,
            max_model_requests: options.max_model_requests,
            resume_recovery: options.resume_recovery,
        }),
        thread_id,
        expected_thread_revision: None,
        expected_source_message: None,
        create: ThreadCreateArgs {
            agents: None,
            connection: None,
            cwd: None,
            model: None,
            effort: None,
            parent_thread_id: None,
        },
        draft: Box::new(draft),
        deliver: options.deliver.unwrap_or_default(),
    }));
    let result = match command.validate() {
        Ok(()) => {
            ipc::call_selected(data_dir, &endpoint.instance_id, command, operation_id, None).await
        }
        Err(error) => Err(error),
    };
    // Only an explicit refusal or definite non-application permits release.
    // A refused submit can also have persisted a recovery draft; Release cannot unpin it.
    let refused = match &result {
        Ok(response) => !response.ok,
        Err(error) => {
            error
                .details
                .as_ref()
                .and_then(|d| d["request_may_have_been_applied"].as_bool())
                == Some(false)
        }
    };
    if refused {
        for attachment_id in pins {
            let _ = transfer
                .call(DraftImageAction::Release { attachment_id })
                .await;
        }
    }
    result
}

fn add(draft: &mut DraftSnapshot, mut attachment: UiAttachment) {
    attachment.position = Some(draft.text.len());
    draft.text.push_str(MARKER);
    draft.attachments.push(attachment);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::TextOptions;

    #[tokio::test]
    async fn external_attachment_send_clap_does_not_allow_two_stdin_consumers() {
        use clap::Parser;
        let prefix = ["shellboy", "message", "send", "--thread", "12345678"];
        let parse = |suffix: &[&str]| {
            crate::cli::Cli::try_parse_from(prefix.into_iter().chain(suffix.iter().copied()))
        };
        assert!(parse(&["--text-stdin", "--attachments-stdin"]).is_err());
        assert!(
            parse(&[
                "--text",
                "hi",
                "--attachments-stdin",
                "--attach-file",
                "a.txt"
            ])
            .is_err()
        );
        let parsed = parse(&[
            "--text",
            "hi",
            "--attach-file",
            "a.txt",
            "--attach-file",
            "b.txt",
        ])
        .unwrap();
        let error = parsed
            .into_command_with_stdin(Path::new("."), &mut tokio::io::empty())
            .await
            .unwrap_err();
        assert!(error.message.contains("#586"));
    }

    #[tokio::test]
    async fn external_attachment_send_is_atomic_and_keeps_sender_label() {
        crate::test_watchdog::watchdog("external attachment send", async {
            let (root, owner, control, server) = crate::tui_attached_fixture::fixture().await;
            let data = root.path().join("data");
            let create = ThreadCreateArgs { agents: None, connection: None, cwd: None, model: None, effort: None, parent_thread_id: None };
            let native = |command| ipc::call(&data, command, None, None);
            let created = native(Command::ThreadCreate(create)).await.unwrap().result.unwrap();
            let thread_id = created["thread_id"].as_str().unwrap();
            let options = |inline, files| MessageSendOptions {
                max_model_requests: None, resume_recovery: false,
                sender_label: Some("Zed".into()), thread_id: Some(thread_id.into()), deliver: None,
                attach_file: files, attachments_stdin: inline,
                text: TextOptions { text: Some("check these".into()), text_stdin: false },
            };
            let batch = serde_json::to_vec(&serde_json::json!([
                {"name":"payload.txt","media_type":"text/plain","data":STANDARD.encode(b"first\r\n")},
                {"name":"broken.png","media_type":"image/png","data":STANDARD.encode(b"not PNG")},
            ])).unwrap();
            let refusal = send_with_input(options(true, vec![]), &data, None, None, &mut batch.as_slice()).await.unwrap_err();
            assert_eq!(refusal.code, ErrorCode::InvalidArgument, "{refusal:?}");
            let send = |filename: &str, data: &[u8]| serde_json::to_vec(&serde_json::json!([
                {"name":filename,"media_type":"text/plain","data":STANDARD.encode(data)},
            ])).unwrap();
            let batch = send("exact.txt", b"first\r\n");
            let response = send_with_input(options(true, vec![]), &data, None, None, &mut batch.as_slice()).await.unwrap();
            assert!(response.ok, "{:?}", response.error);
            let first = response.result.unwrap()["message_id"].as_str().unwrap().to_owned();
            let file = root.path().join("local.gif");
            let image = b"GIF89a\x01\x00\x01\x00\x80\x00\x00\x00\x00\x00\xff\xff\xff\x21\xf9\x04\x01\x00\x00\x00\x00\x2c\x00\x00\x00\x00\x01\x00\x01\x00\x00\x02\x02\x44\x01\x00\x3b";
            std::fs::write(&file, image).unwrap();
            let response = send_with_input(options(false, vec![file]), &data, None, None, &mut tokio::io::empty()).await.unwrap();
            assert!(response.ok, "{:?}", response.error);
            let second = response.result.unwrap()["message_id"].as_str().unwrap().to_owned();
            let saved = owner.db.call(move |db| {
                let mut query = db.prepare("SELECT source_node_id, input_kind, absolute_path, ownership FROM attachment_ref ORDER BY input_kind")?;
                let refs = query.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
                assert_eq!(refs.len(), 2);
                assert_eq!((&refs[0].0, refs[0].1.as_str()), (&first, "file"));
                assert_eq!((&refs[1].0, refs[1].1.as_str()), (&second, "image"));
                assert!(refs.iter().all(|row| row.3 == "managed_clipboard"));
                assert_eq!(std::fs::read(&refs[0].2).unwrap(), b"first\r\n");
                assert_eq!(std::fs::read(&refs[1].2).unwrap(), image);
                Ok((first, second))
            }).await.unwrap();
            for message_id in [saved.0, saved.1] {
                let message = native(Command::MessageGet(crate::protocol::MessageTarget {message_id, source_thread_id: None})).await.unwrap();
                assert!(message.ok, "{:?}", message.error);
                let result = message.result.unwrap();
                assert_eq!(result["sender"]["label"], "Zed", "{result}");
                assert_eq!(result["sender"]["kind"], "external_cli", "{result}");
            }
            server.shutdown().await.unwrap();
            control.shutdown().await.unwrap();
            owner.shutdown().await.unwrap();
        }).await.unwrap();
    }
}
