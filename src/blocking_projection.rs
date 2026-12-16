//! Process-wide bounded blocking lane shared by owner and terminal composition.
/// Finite blocking admission for display projections.
pub(crate) async fn work<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, crate::protocol::ApiError> {
    use crate::protocol::{ApiError, ErrorCode};
    static SLOTS: std::sync::OnceLock<std::sync::Arc<tokio::sync::Semaphore>> =
        std::sync::OnceLock::new();
    let permit = SLOTS
        .get_or_init(|| std::sync::Arc::new(tokio::sync::Semaphore::new(2)))
        .clone()
        .acquire_owned()
        .await
        .map_err(|_| ApiError::new(ErrorCode::InvalidState, "Presentation workers closed"))?;
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        work()
    })
    .await
    .map_err(|_| ApiError::new(ErrorCode::IoFailed, "Presentation worker failed"))
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tests {
    use shellboy_tui::history_node::UiNode;

    #[tokio::test(flavor = "current_thread")]
    async fn metadata_omission_rerender_stays_bounded_on_core_worker() {
        let source = format!(
            "{}[link](https://example.com)\n\n{}",
            "paragraph with **bold** repeated words. ".repeat(1500),
            "trailing prose with `code` repeated words.\n".repeat(100),
        );
        let anchor = source.find("[link]").unwrap();
        let payload = serde_json::to_string(&serde_json::json!({"text":source})).unwrap();
        let ui_thread = std::thread::current().id();
        let worker = super::work(move || {
            // The owner's display extent, projected and laid out like the client.
            let make = |offset: Option<usize>| {
                let (value, text, _) =
                    crate::history::display_source::decode("assistant", Some(&payload), None);
                let (extent, _) = crate::history::display_source::extent(&text, offset);
                let window = &text[extent.clone()];
                let base = text[..extent.start].chars().count();
                let mut presentation =
                    shellboy_tui::presentation::project("assistant", &value, window, base);
                shellboy_tui::presentation::render_markdown(&mut presentation, 76);
                UiNode {
                    text: window.into(),
                    presentation,
                    ..Default::default()
                }
            };
            (std::thread::current().id(), make(None), make(Some(anchor)))
        })
        .await
        .unwrap();
        let (worker_thread, full, anchored) = worker;
        assert_ne!(worker_thread, ui_thread);
        assert!(full.presentation.metadata_limited);
        assert!(anchored.text.len() <= crate::history::display_source::MAX_ANCHORED_BODY_BYTES);
        assert!(anchored.presentation.metadata_limited);
        assert!(anchored.presentation.blocks.iter().any(|block| {
            block
                .rendered
                .as_ref()
                .is_some_and(|rendered| rendered.omitted)
        }));
        assert!(
            anchored
                .presentation
                .links
                .iter()
                .any(|link| link.url == "https://example.com")
        );
    }
}
