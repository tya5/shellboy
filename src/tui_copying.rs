//! Bounded canonical copy preparation in existing read/presentation workers.
use crate::protocol::{
    ApiError, Command, DEFAULT_ENCODING, ErrorCode, HistoryReadArgs, MAX_BODY_BYTES,
};
use crate::shared::startup::UiLanguage;
use shellboy_protocol::history_reply::HistoryBody;
use shellboy_tui::copy_presentation::BLOCKS;
use shellboy_tui::copy_presentation::{CopyBlock, CopyOffer};
use shellboy_tui::i18n::local;
const SOURCE_BYTES: usize = 1024 * 1024;
const SOURCE_PAGES: usize = 64;

#[derive(Debug)]
enum CopyError {
    Limit,
    ReferenceChanged,
    Unavailable(String),
    Stalled,
    SourceChanged,
    MissingBlock,
}
impl CopyError {
    fn error(&self, language: UiLanguage) -> ApiError {
        let (code, message) = match self {
            Self::Limit => (ErrorCode::InputLimit, local!(language,
                "コピーの取得上限を超えました。oで原文を開き、nで続きを確認してください（history readでも取得できます）",
                "Copy retrieval limit exceeded. Press o to open the source and n to continue (also available through history read)").into()),
            Self::ReferenceChanged => (ErrorCode::TargetUnavailable, local!(language,
                "原文の参照先が変わりました", "The source reference has changed").into()),
            Self::Unavailable(reason) => (ErrorCode::OutputExpired, match language {
                UiLanguage::Ja => format!("原文を取得できません: {reason}"),
                UiLanguage::En => format!("Cannot retrieve the source: {reason}"),
            }),
            Self::Stalled => (ErrorCode::IoFailed, local!(language,
                "原文の続きが進みません", "Source pagination is not advancing").into()),
            Self::SourceChanged => (ErrorCode::TargetUnavailable, local!(language,
                "原文が更新されました。bでコードの塊を選び直してください",
                "The source has changed. Press b to select the code block again").into()),
            Self::MissingBlock => (ErrorCode::InvalidArgument, local!(language,
                "指定したコードの塊がありません", "The selected code block does not exist").into()),
        };
        ApiError::new(code, message)
    }
}
fn limit(language: UiLanguage) -> ApiError {
    CopyError::Limit.error(language)
}
async fn source(
    owner: &crate::tui_host::SelectedOwner<'_>,
    node_id: String,
    budget: usize,
    language: UiLanguage,
) -> Result<String, ApiError> {
    let mut text = String::new();
    let mut cursor = None;
    let mut seen = std::collections::HashSet::new();
    for _ in 0..SOURCE_PAGES {
        let body: HistoryBody = owner
            .call(Command::HistoryRead(HistoryReadArgs {
                excerpt_chars: None,
                node_ids: None,
                display: None,
                end_message_only: false,
                parts: false,
                node_id: node_id.clone(),
                limit_bytes: MAX_BODY_BYTES,
                cursor,
                encoding: DEFAULT_ENCODING.into(),
            }))
            .await
            .map_err(|error| {
                if error.code == ErrorCode::CursorExpired {
                    CopyError::SourceChanged.error(language)
                } else {
                    error
                }
            })?;
        if body.node_id != node_id {
            return Err(CopyError::ReferenceChanged.error(language));
        }
        if let Some(reason) = body.tombstone_reason {
            return Err(CopyError::Unavailable(reason).error(language));
        }
        if text.len().saturating_add(body.text.len()) > budget {
            return Err(limit(language));
        }
        text.push_str(&body.text);
        let Some(next) = body.next_cursor else {
            return Ok(text);
        };
        if !seen.insert(next.clone()) {
            return Err(CopyError::Stalled.error(language));
        }
        cursor = Some(next);
    }
    Err(limit(language))
}
fn summaries(text: &str, language: UiLanguage) -> Result<Vec<CopyBlock>, ApiError> {
    shellboy_tui::copy_presentation::summaries(text).ok_or_else(|| limit(language))
}
fn source_hash(text: &str) -> String {
    crate::digest::sha256_hex(text.as_bytes())
}
pub(crate) async fn choices(
    language: UiLanguage,
    owner: &crate::tui_host::SelectedOwner<'_>,
    node_id: String,
) -> Result<CopyOffer, ApiError> {
    let text = source(owner, node_id, SOURCE_BYTES, language).await?;
    crate::blocking_projection::work(move || {
        Ok(CopyOffer {
            source_hash: source_hash(&text),
            blocks: summaries(&text, language)?,
        })
    })
    .await?
}
pub(crate) async fn text(
    language: UiLanguage,
    owner: &crate::tui_host::SelectedOwner<'_>,
    node_id: String,
    block: Option<usize>,
    expected_hash: Option<String>,
) -> Result<String, ApiError> {
    if block.is_some_and(|index| index >= BLOCKS) {
        return Err(limit(language));
    }
    let text = source(
        owner,
        node_id,
        if block.is_some() {
            SOURCE_BYTES
        } else {
            MAX_BODY_BYTES as usize
        },
        language,
    )
    .await?;
    crate::blocking_projection::work(move || {
        if expected_hash
            .as_ref()
            .is_some_and(|expected| expected != &source_hash(&text))
        {
            return Err(CopyError::SourceChanged.error(language));
        }
        let result = if let Some(index) = block {
            shellboy_tui::presentation::markdown_code_blocks(&text)
                .nth(index)
                .map(|b| b.text)
                .ok_or_else(|| CopyError::MissingBlock.error(language))?
        } else {
            text
        };
        if result.len() > MAX_BODY_BYTES as usize {
            return Err(limit(language));
        }
        Ok(result)
    })
    .await?
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tests {
    use super::*;
    use crate::{control::Control, tui_host::selected_owner};
    #[test]
    fn generated_copy_failures_honor_both_languages_without_changing_source_reason() {
        let reason = "fixture reason: \u{4fdd}\u{5b58}\u{6e08}\u{307f} \u{25c9}";
        for (failure, code, japanese, english) in [
            (CopyError::Limit, ErrorCode::InputLimit,
             "コピーの取得上限を超えました。oで原文を開き、nで続きを確認してください（history readでも取得できます）".into(),
             "Copy retrieval limit exceeded. Press o to open the source and n to continue (also available through history read)".into()),
            (CopyError::ReferenceChanged, ErrorCode::TargetUnavailable,
             "原文の参照先が変わりました".into(), "The source reference has changed".into()),
            (CopyError::Unavailable(reason.into()), ErrorCode::OutputExpired,
             format!("原文を取得できません: {reason}"), format!("Cannot retrieve the source: {reason}")),
            (CopyError::Stalled, ErrorCode::IoFailed,
             "原文の続きが進みません".into(), "Source pagination is not advancing".into()),
            (CopyError::SourceChanged, ErrorCode::TargetUnavailable,
             "原文が更新されました。bでコードの塊を選び直してください".into(),
             "The source has changed. Press b to select the code block again".into()),
            (CopyError::MissingBlock, ErrorCode::InvalidArgument,
             "指定したコードの塊がありません".into(), "The selected code block does not exist".into()),
        ] {
            for (language, expected) in [(UiLanguage::Ja, japanese), (UiLanguage::En, english)] {
                let error = failure.error(language);
                assert_eq!(error.code, code);
                assert_eq!(error.message, expected);
                assert!(error.hint.is_none());
                assert!(error.details.is_none());
            }
        }
        assert!(limit(UiLanguage::default()).message.is_ascii());
        assert!(
            limit(UiLanguage::Ja)
                .message
                .contains("（history readでも取得できます）")
        );
    }

    #[tokio::test]
    async fn workers_use_default_en_and_explicit_ja_without_changing_copy_bytes() {
        for (settings, language) in [
            ("", UiLanguage::En),
            ("[ui]\nlanguage='ja'\n", UiLanguage::Ja),
        ] {
            let root = tempfile::tempdir().unwrap();
            let config = root.path().join("config.toml");
            std::fs::write(&config, format!("default_connection='fixture'\ndefault_model='fixture-model'\n[connections.fixture]\nbase_url='http://127.0.0.1:9/v1'\n{settings}")).unwrap();
            let owner = crate::app::DataOwner::start(
                Some(config),
                Some(root.path().join("data")),
                root.path().into(),
            )
            .await
            .unwrap();
            let control = Control::new(&owner, root.path().into());
            let original = "本文 e\u{301} 🦀（source）";
            control.store.database.call(move |db| {
                let tx = db.transaction()?;
                tx.execute("INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at)VALUES('copy','/','/AGENTS.md','fixture','fixture-model','now')", [])?;
                for (id, body) in [("plain", original.to_owned()), ("blocks", "```text\nsource\n```\n\n".repeat(BLOCKS + 1))] {
                    crate::history::append_node(&tx, "copy", id, None, "user", &serde_json::json!({"role":"user","content":body}), "2026-10-31T12:34:00Z")?;
                }
                tx.commit()?;
                Ok(())
            }).await.unwrap();
            let (rpc, requests) = tokio::sync::mpsc::channel(16);
            let server = crate::ipc::LocalServer::bind(&owner, rpc).await.unwrap();
            let dispatcher = tokio::spawn(control.clone().serve(requests));
            assert_eq!(control.store.config.ui.language, language);
            let native = selected_owner(&control);
            let expected = limit(language);
            let rejected = text(language, &native, "plain".into(), Some(BLOCKS), None)
                .await
                .unwrap_err();
            assert_eq!(
                (rejected.code, rejected.message),
                (expected.code, expected.message.clone())
            );
            let rejected = choices(language, &native, "blocks".into())
                .await
                .unwrap_err();
            assert_eq!(
                (rejected.code, rejected.message),
                (expected.code, expected.message.clone())
            );
            let rejected = source(&native, "plain".into(), 1, language)
                .await
                .unwrap_err();
            assert_eq!(
                (rejected.code, rejected.message),
                (expected.code, expected.message)
            );
            let rejected = text(
                language,
                &native,
                "plain".into(),
                None,
                Some("stale".into()),
            )
            .await
            .unwrap_err();
            assert_eq!(
                rejected.message,
                CopyError::SourceChanged.error(language).message
            );
            assert_eq!(
                text(language, &native, "plain".into(), None, None)
                    .await
                    .unwrap(),
                original
            );
            server.shutdown().await.unwrap();
            dispatcher.await.unwrap();
            control.shutdown().await.unwrap();
            drop(control);
            owner.shutdown().await.unwrap();
        }
    }

    #[test]
    fn summaries_count_unicode_and_retain_parser_order_without_rendered_labels() {
        let items = summaries(
            "text\n```rust\n界e\u{301}\n```\n\n    indented\n",
            UiLanguage::En,
        )
        .unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].chars, 4);
        assert_eq!(items[0].preview, "界e\u{301}");
        assert_eq!(items[1].index, 1);
        for language in [UiLanguage::En, UiLanguage::Ja] {
            assert_eq!(
                summaries(&"```\nx\n```\n\n".repeat(129), language)
                    .unwrap_err()
                    .message,
                limit(language).message
            );
        }
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn canonical_code_choices_read_past_a_page_but_never_copy_a_prefix_or_changed_source() {
    use crate::protocol::ErrorCode;
    let (_root, owner, control, server) = crate::tui_attached_fixture::fixture().await;
    let code = "日本語 e\u{301}🙂\n";
    let long = format!("{}\n\n```text\n{code}```\n", "prose ".repeat(12000));
    let large_block = format!("```text\n{}\n```", "x".repeat(70000));
    owner.db.call(move |db| {
        let tx = db.transaction()?;
        for (id, text) in [("copy-long", long), ("copy-large-block", large_block),
            ("copy-too-large", "x".repeat(1024 * 1024 + 1))] {
            crate::history::append_node(&tx, "thread", id, Some("target-run"), "assistant_response",
                &serde_json::json!({"role":"assistant","content":[{"type":"output_text","text":text}]}), "now")?;
        }
        tx.commit()?;
        Ok(())
    }).await.unwrap();
    let offer = crate::tui_copying::choices(
        control.store.config.ui.language,
        &crate::tui_host::selected_owner(&control),
        "copy-long".into(),
    )
    .await
    .unwrap();
    assert_eq!(offer.blocks.len(), 1);
    assert_eq!(offer.blocks[0].chars, code.chars().count());
    assert_eq!(
        crate::tui_copying::text(
            control.store.config.ui.language,
            &crate::tui_host::selected_owner(&control),
            "copy-long".into(),
            Some(0),
            Some(offer.source_hash.clone())
        )
        .await
        .unwrap(),
        code
    );
    assert_eq!(
        crate::tui_copying::text(
            control.store.config.ui.language,
            &crate::tui_host::selected_owner(&control),
            "copy-long".into(),
            None,
            None
        )
        .await
        .unwrap_err()
        .code,
        ErrorCode::InputLimit
    );
    assert_eq!(
        crate::tui_copying::text(
            control.store.config.ui.language,
            &crate::tui_host::selected_owner(&control),
            "copy-long".into(),
            Some(8),
            None
        )
        .await
        .unwrap_err()
        .code,
        ErrorCode::InvalidArgument
    );
    assert_eq!(
        crate::tui_copying::text(
            control.store.config.ui.language,
            &crate::tui_host::selected_owner(&control),
            "copy-long".into(),
            Some(128),
            None
        )
        .await
        .unwrap_err()
        .code,
        ErrorCode::InputLimit
    );
    assert_eq!(
        crate::tui_copying::text(
            control.store.config.ui.language,
            &crate::tui_host::selected_owner(&control),
            "copy-large-block".into(),
            Some(0),
            None
        )
        .await
        .unwrap_err()
        .code,
        ErrorCode::InputLimit
    );
    assert_eq!(
        crate::tui_copying::choices(
            control.store.config.ui.language,
            &crate::tui_host::selected_owner(&control),
            "copy-too-large".into()
        )
        .await
        .unwrap_err()
        .code,
        ErrorCode::InputLimit
    );
    owner
        .db
        .call(|db| {
            let payload = serde_json::json!({"role":"assistant","content":"```text\nchanged\n```"}).to_string();
            db.execute(
                "UPDATE node SET payload_json=?1,payload_bytes=?2,body_hash=?3,payload_revision=payload_revision+1 WHERE id='copy-long'",
                rusqlite::params![payload, payload.len() as i64, crate::digest::sha256_hex(payload.as_bytes())],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    assert_eq!(
        crate::tui_copying::text(
            control.store.config.ui.language,
            &crate::tui_host::selected_owner(&control),
            "copy-long".into(),
            Some(0),
            Some(offer.source_hash)
        )
        .await
        .unwrap_err()
        .code,
        ErrorCode::TargetUnavailable
    );
    server.shutdown().await.unwrap();
    control.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod worker_tests {
    use crate::tui_attached_fixture::{finish_bridge, fixture_with_language, run_injected_fixture};
    use shellboy_tui::{ui_action::UiAction, ui_update::UiUpdate};

    #[derive(Default)]
    struct ScopeClipboard {
        calls: std::sync::Mutex<Vec<(String, usize)>>,
    }
    impl crate::frontend::ClipboardBackend for ScopeClipboard {
        fn capture(
            &self,
            _: u64,
            _: tokio_util::sync::CancellationToken,
        ) -> crate::frontend::ClipboardFuture<'_, crate::attachments::clipboard::ClipboardPixels>
        {
            panic!("copy scope fixture must not capture the host clipboard")
        }
        fn copy(
            &self,
            text: String,
            _: crate::config::CopyBackend,
            budget: usize,
            _: u64,
            _: tokio_util::sync::CancellationToken,
        ) -> crate::frontend::ClipboardFuture<'_, crate::attachments::clipboard::CopyOutcome>
        {
            let mut calls = self.calls.lock().unwrap();
            let outcome = calls.len() % 3;
            calls.push((text, budget));
            Box::pin(async move {
                match outcome {
                    0 => Ok(crate::attachments::clipboard::CopyOutcome::OsCopied),
                    1 => Ok(crate::attachments::clipboard::CopyOutcome::TerminalRequest(
                        b"fixture OSC52 request".to_vec(),
                    )),
                    _ => Err(crate::protocol::ApiError::new(
                        crate::protocol::ErrorCode::IoFailed,
                        "fixture copy failure",
                    )),
                }
            })
        }
    }
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn copy_worker_preserves_raw_scope_budget_and_distinguishes_os_completion_from_terminal_request()
     {
        use shellboy_tui::ui_diagnostics::CopyScope;
        let (root, owner, control, server) = fixture_with_language("ja").await;
        let clipboard = std::sync::Arc::new(ScopeClipboard::default());
        let (sender, receiver) =
            shellboy_tui::action_channel::channel::<crate::client_operation::ClientOperation>(16);
        let (updates, incoming) = std::sync::mpsc::sync_channel(128);
        let bridge = tokio::spawn(run_injected_fixture(
            control,
            receiver,
            updates,
            root.path().into(),
            owner,
            server,
            clipboard.clone(),
            std::sync::Arc::new(tokio::sync::Semaphore::new(2)),
        ));
        let raw = "raw\u{1b}[31m 日本語\n";
        for scope in [
            CopyScope::OriginalPage { has_more: true },
            CopyScope::OriginalPage { has_more: false },
            CopyScope::ManagementPage { has_more: true },
            CopyScope::ManagementPage { has_more: false },
            CopyScope::Value,
            CopyScope::Body,
            CopyScope::CodeBlock { index: 0 },
        ] {
            for outcome in 0..3 {
                sender
                    .try_send(UiAction::CopyText {
                        text: raw.into(),
                        scope,
                    })
                    .unwrap();
                let (mut terminal, mut result) = (Vec::new(), None);
                crate::test_watchdog::watchdog("copy worker preserves raw scope budget and distinguishes os completion from terminal request", async {
                let deadline = crate::test_watchdog::deadline::Deadline::new("attached UI update");
                while result.is_none() {
                    let first = tokio::task::block_in_place(|| deadline.receive(&incoming)).unwrap();
                    for update in std::iter::once(first).chain(incoming.try_iter()) {
                        match update {
                            UiUpdate::TerminalRequest { bytes } => terminal.push(bytes),
                            UiUpdate::Status { text, .. } => result = Some(text),
                            _ => {}
                        }
                    }
                }
            })
            .await
            .unwrap();
                let text = result.unwrap();
                match outcome {
                    0 => assert!(terminal.is_empty()),
                    1 => assert_eq!(terminal, [b"fixture OSC52 request".to_vec()]),
                    _ => {
                        assert!(text.contains("fixture copy failure"));
                        assert!(terminal.is_empty());
                    }
                }
            }
        }
        {
            let calls = clipboard.calls.lock().unwrap();
            assert_eq!(calls.len(), 21);
            assert!(
                calls
                    .iter()
                    .all(|(text, budget)| text == raw && *budget == 65536)
            );
        }
        sender.try_send(UiAction::Quit).unwrap();
        finish_bridge(bridge, &incoming).await;
    }
}
