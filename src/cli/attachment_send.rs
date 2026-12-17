use super::{
    ConversationIds, MAX_STDIN_TEXT_BYTES, MessageSendOptions, inline_text, read_text,
    resolve_id_arguments, resolved_owner_id,
};
use crate::{
    attachments::ImageFormat,
    ipc,
    protocol::{
        ApiError, AttachmentKind, Command, DRAFT_IMAGE_CHUNK_BYTES, DraftExternalSend,
        DraftImageAction, DraftImageArgs, DraftImageResult, DraftSubmitArgs, ErrorCode,
        IdResolveArgs, Origin, Response, ThreadCreateArgs, Validate, sender::validate_sender_label,
    },
};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::Deserialize;
use serde_json::Value;
use shellboy_protocol::draft::{DraftSnapshot, MARKER, UiAttachment};
use std::{io::Cursor, path::Path};
use tokio::io::{AsyncRead, AsyncReadExt};

// Envelope, names, MIME, whitespace, and independent padding for each item.
const STDIN_OVERHEAD: u64 = 1024 * 1024;

fn stdin_limit(batch_bytes: u64) -> Result<u64, ApiError> {
    batch_bytes
        .div_ceil(3)
        .checked_mul(4)
        .and_then(|bytes| {
            bytes.checked_add(STDIN_OVERHEAD + (MAX_STDIN_TEXT_BYTES as u64 * 6) + 2 + 1)
        })
        .ok_or_else(|| {
            ApiError::new(
                ErrorCode::InputLimit,
                "Owner attachment budget cannot be represented as attachment JSON",
            )
        })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct InlineAttachment<'a> {
    name: String,
    media_type: String,
    #[serde(borrow)]
    data: std::borrow::Cow<'a, str>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StdinMessage<'a> {
    #[serde(borrow)]
    text: &'a serde_json::value::RawValue,
    #[serde(borrow, default)]
    attachments: Vec<InlineAttachment<'a>>,
}

struct Transfer<'a> {
    endpoint: &'a ipc::ReadEndpoint,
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
        let reply = self
            .endpoint
            .call_selected(
                Command::DraftImage(DraftImageArgs {
                    instance_id: self.instance.into(),
                    draft_id: self.draft_id.into(),
                    action,
                }),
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
    client: &ipc::Client,
    origin: Option<&Origin>,
    operation_id: Option<String>,
) -> Result<Response<Value>, ApiError> {
    send_with_input(
        options,
        client,
        origin,
        operation_id,
        &mut tokio::io::stdin(),
    )
    .await
}

async fn send_with_input(
    options: MessageSendOptions,
    client: &ipc::Client,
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
    let thread_id = options.thread_id;
    if thread_id.as_deref().is_none_or(str::is_empty) {
        return Err(invalid("Attachment input requires --thread"));
    }
    let endpoint = client.select().await?;
    let selected = |command| endpoint.call_selected(command, None);
    let thread_id = resolve_id_arguments(
        ConversationIds {
            thread_id,
            parent_thread_id: None,
        },
        |kind, prefix| {
            let request = selected(Command::IdResolve(IdResolveArgs {
                kind,
                prefix,
                include_pending_duties: false,
            }));
            async move { resolved_owner_id(request.await?) }
        },
    )
    .await?
    .thread_id;
    let mut draft = DraftSnapshot::default();
    let draft_id = draft.draft_id.clone();
    let transfer = Transfer {
        endpoint: &endpoint,
        instance: endpoint.instance_id(),
        draft_id: &draft_id,
    };
    let mut inline = Vec::new();
    let records = if options.stdin_json {
        let DraftImageResult::Limits { request_bytes } =
            transfer.call(DraftImageAction::Limits).await?
        else {
            return Err(invalid_reply());
        };
        let read_limit = stdin_limit(request_bytes)?;
        stdin
            .take(read_limit)
            .read_to_end(&mut inline)
            .await
            .map_err(|_| read_failed())?;
        if inline.len() as u64 == read_limit {
            return Err(ApiError::new(
                ErrorCode::InputLimit,
                "Message JSON exceeds the CLI byte limit",
            ));
        }
        let input: StdinMessage<'_> = serde_json::from_slice(&inline).map_err(|_| {
            invalid("Expected a message JSON object with text and optional attachments")
        })?;
        let text: String = serde_json::from_str(input.text.get())
            .map_err(|_| invalid("Message JSON text must be a string"))?;
        draft.text = inline_text(text)?;
        let payload_chars: u64 = input
            .attachments
            .iter()
            .map(|item| {
                // Allow independent padding for each item within the envelope budget.
                item.data.len().saturating_sub(4) as u64
            })
            .sum();
        if (inline.len() as u64).saturating_sub(payload_chars + input.text.get().len() as u64)
            > STDIN_OVERHEAD
        {
            return Err(ApiError::new(
                ErrorCode::InputLimit,
                "Message JSON envelope exceeds the CLI byte limit",
            ));
        }
        if input.attachments.is_empty() {
            let command = Command::MessageSend(crate::protocol::MessageSendArgs {
                max_model_requests: options.max_model_requests,
                human: false,
                resume_recovery: options.resume_recovery,
                sender_label: options.sender_label,
                thread_id,
                text: draft.text,
                deliver: options.deliver.unwrap_or_default(),
            });
            command.validate()?;
            return endpoint.call_selected(command, operation_id).await;
        }
        input.attachments
    } else {
        draft.text = read_text(options.text, stdin).await?;
        Vec::new()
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
        Ok(()) => endpoint.call_selected(command, operation_id).await,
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
    use crate::{
        cli::TextOptions,
        protocol::{AttachmentListArgs, HistoryListArgs, HistoryReadArgs},
    };

    #[tokio::test]
    async fn external_attachment_send_clap_does_not_allow_two_stdin_consumers() {
        use clap::Parser;
        let prefix = ["shellboy", "message", "send", "--thread", "12345678"];
        let parse = |suffix: &[&str]| {
            crate::cli::Cli::try_parse_from(prefix.into_iter().chain(suffix.iter().copied()))
        };
        assert!(parse(&["--text-stdin", "--stdin-json"]).is_err());
        assert!(parse(&["--text", "hi", "--stdin-json"]).is_err());
        assert!(parse(&["--stdin-json", "--attach-file", "a.txt"]).is_err());
        assert!(parse(&["--stdin-json"]).is_ok());
        assert!(parse(&["--text", "hi", "--stdin-json", "--attach-file", "a.txt"]).is_err());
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
            let history = || native(Command::HistoryList(HistoryListArgs {
                thread_id: thread_id.into(), limit: 10, cursor: None, excerpt_chars: 256,
                run_id: None, since: None, shell_state: None,
            }));
            let before = history().await.unwrap().result.unwrap();
            // The running owner's limits remain usable even when the editor cannot read its file.
            let config = root.path().join("config.toml");
            std::fs::remove_file(&config).unwrap();
            std::fs::create_dir(&config).unwrap();
            let config_read = native(Command::ConfigGet(crate::protocol::ConfigGetArgs {})).await.unwrap();
            assert_eq!(config_read.error.unwrap().code, ErrorCode::IoFailed);
            let options = |inline: bool, files, text: &str| MessageSendOptions {
                max_model_requests: None, resume_recovery: false,
                sender_label: Some("Zed".into()), thread_id: Some(thread_id[..8].into()), deliver: None,
                attach_file: files, stdin_json: inline,
                text: TextOptions { text: (!inline).then(|| text.into()), text_stdin: false },
            };
            let batch = serde_json::to_vec(&serde_json::json!({"text":"must not admit text alone", "attachments":[
                {"name":"payload.txt","media_type":"text/plain","data":STANDARD.encode(b"first\r\n")},
                {"name":"broken.png","media_type":"image/png","data":STANDARD.encode(b"not PNG")},
            ]})).unwrap();
            let refusal = send_with_input(options(true, vec![], "must not admit text alone"), &ipc::Client::published(data.clone()), None, None, &mut batch.as_slice()).await.unwrap_err();
            assert_eq!(refusal.code, ErrorCode::InvalidArgument, "{refusal:?}");
            let after = history().await.unwrap().result.unwrap();
            assert_eq!(before["items"], after["items"], "A refused batch added History");
            let exact_text = format!("read the file\n{}\0end", "a".repeat(140 * 1024));
            let send = |filename: &str, data: &[u8]| serde_json::to_vec(&serde_json::json!({"text":exact_text, "attachments":[
                {"name":filename,"media_type":"text/plain","data":STANDARD.encode(data)},
            ]})).unwrap();
            let batch = send("exact.txt", b"first\r\n");
            let response = send_with_input(options(true, vec![], "read the file"), &ipc::Client::published(data.clone()), None, None, &mut batch.as_slice()).await.unwrap();
            assert!(response.ok, "{:?}", response.error);
            let first = response.result.unwrap()["message_id"].as_str().unwrap().to_owned();
            let file = root.path().join("local.gif");
            let image = b"GIF89a\x01\x00\x01\x00\x80\x00\x00\x00\x00\x00\xff\xff\xff\x21\xf9\x04\x01\x00\x00\x00\x00\x2c\x00\x00\x00\x00\x01\x00\x01\x00\x00\x02\x02\x44\x01\x00\x3b";
            std::fs::write(&file, image).unwrap();
            let response = send_with_input(options(false, vec![file.clone()], "inspect the image"), &ipc::Client::published(data.clone()), None, None, &mut tokio::io::empty()).await.unwrap();
            assert!(response.ok, "{:?}", response.error);
            let second = response.result.unwrap()["message_id"].as_str().unwrap().to_owned();
            let text_only = "plain JSON text\n  with exact whitespace";
            let envelope = serde_json::to_vec(&serde_json::json!({"text":text_only})).unwrap();
            let response = send_with_input(options(true, vec![], ""), &ipc::Client::published(data.clone()), None, None, &mut envelope.as_slice()).await.unwrap();
            assert!(response.ok, "{:?}", response.error);
            let third = response.result.unwrap()["message_id"].as_str().unwrap().to_owned();
            let attachments = native(Command::AttachmentList(AttachmentListArgs {
                attachment_ids: None, thread_id: Some(thread_id.into()), limit: 10, cursor: None,
            })).await.unwrap();
            assert!(attachments.ok, "{:?}", attachments.error);
            let attachments = attachments.result.unwrap();
            let attachments = attachments["items"].as_array().unwrap();
            assert_eq!(attachments.len(), 2);
            for (node_id, text, expected_attachment) in [
                (first, exact_text.as_str(), Some(("file", b"first\r\n".as_slice()))),
                (second, "inspect the image", Some(("image", image.as_slice()))),
                (third, text_only, None),
            ] {
                let mut cursor = None;
                let mut actual = String::new();
                loop {
                    let body = native(Command::HistoryRead(HistoryReadArgs {
                        node_id: node_id.clone(), node_ids: None, excerpt_chars: None, display: None,
                        end_message_only: false, parts: false, limit_bytes: 65536,
                        cursor, encoding: "utf-8".into(),
                    })).await.unwrap();
                    assert!(body.ok, "{:?}", body.error);
                    let body = body.result.unwrap();
                    assert_eq!(body["provenance"]["sender"]["label"], "Zed");
                    assert_eq!(body["provenance"]["sender"]["kind"], "external_cli");
                    actual.push_str(body["text"].as_str().unwrap());
                    cursor = body["next_cursor"].as_str().map(str::to_owned);
                    if cursor.is_none() { break; }
                }
                assert!(actual == text, "History text differs ({} vs {} bytes)", actual.len(), text.len());
                let attachment = attachments.iter().find(|item| item["source_node_id"] == node_id);
                if let Some((kind, expected_bytes)) = expected_attachment {
                    let attachment = attachment.unwrap();
                    assert_eq!(attachment["kind"], kind);
                    let path = attachment["path"].as_str().unwrap();
                    assert_ne!(Path::new(path), file);
                    assert_eq!(std::fs::read(path).unwrap(), expected_bytes);
                } else {
                    assert!(attachment.is_none());
                }
            }
            server.shutdown().await.unwrap();
            control.shutdown().await.unwrap();
            owner.shutdown().await.unwrap();
        }).await.unwrap();
    }
}
