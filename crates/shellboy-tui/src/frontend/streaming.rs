//! Verify the anchor of a previously displayed source against saved History.
use super::{Host, UiNode};
use crate::ui_update::UiUpdate;

/// Compare finite displayed source windows on the existing preparation worker.
/// A unique substring is sufficient only when the whole canonical body is known.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RebaseFailure {
    Unavailable,
    CanonicalOutsideWindow,
    SourceOutsideWindow,
    DifferentBody,
    Ambiguous,
    DifferentReasoning,
}
impl RebaseFailure {
    fn message(self, language: shellboy_protocol::startup::UiLanguage) -> &'static str {
        use crate::i18n::local;
        match self {
            Self::Unavailable => local!(
                language,
                "確定本文の可用性を確認できない",
                "Cannot verify that the saved body is available"
            ),
            Self::CanonicalOutsideWindow => local!(
                language,
                "確定本文が取得窓の範囲外",
                "The saved body is outside the retrieved window"
            ),
            Self::SourceOutsideWindow => local!(
                language,
                "生成中の位置が保持窓の範囲外",
                "The streaming position is outside the retained window"
            ),
            Self::DifferentBody => local!(
                language,
                "生成途中と確定本文が異なる",
                "The streamed and saved bodies differ"
            ),
            Self::Ambiguous => local!(
                language,
                "同じ本文範囲が複数あり対応が不明",
                "The same body occurs multiple times; correspondence is ambiguous"
            ),
            Self::DifferentReasoning => local!(
                language,
                "reasoningと本文の区切りが異なる",
                "The reasoning and body boundaries differ"
            ),
        }
    }
}
fn corresponding_offset(
    source: &UiNode,
    canonical: &UiNode,
    offset: usize,
) -> Result<usize, RebaseFailure> {
    if canonical.presentation.kind != crate::presentation::PresentationKind::Assistant {
        return Err(RebaseFailure::Unavailable);
    }
    if canonical.base_char_offset != 0
        || canonical.text.chars().count() != canonical.total_chars
        || canonical.presentation.body_extent_unknown
    {
        return Err(RebaseFailure::CanonicalOutsideWindow);
    }
    let source_chars = source.text.chars().count();
    if source.text.is_empty()
        || offset < source.base_char_offset
        || offset > source.base_char_offset.saturating_add(source_chars)
    {
        return Err(RebaseFailure::SourceOutsideWindow);
    }
    if source.base_char_offset == 0
        && source.total_chars == canonical.total_chars
        && source.text == canonical.text
        && source.reasoning_ranges == canonical.reasoning_ranges
    {
        return Ok(offset);
    }
    let Some(byte) = canonical.text.find(&source.text) else {
        return Err(RebaseFailure::DifferentBody);
    };
    let after_first = byte
        + canonical.text[byte..]
            .chars()
            .next()
            .map_or(0, char::len_utf8);
    if canonical.text[after_first..].contains(&source.text) {
        return Err(RebaseFailure::Ambiguous);
    }
    let start = canonical.text[..byte].chars().count();
    let ranges = |ranges: &[(usize, usize)], base: usize| {
        ranges
            .iter()
            .filter_map(|&(a, b)| {
                let a = a.max(base);
                let b = b.min(base.saturating_add(source_chars));
                (a < b).then_some((a - base, b - base))
            })
            .collect::<Vec<_>>()
    };
    if ranges(&source.reasoning_ranges, source.base_char_offset)
        != ranges(&canonical.reasoning_ranges, start)
    {
        return Err(RebaseFailure::DifferentReasoning);
    }
    Ok(start + offset - source.base_char_offset)
}
pub(super) async fn rebase<H: Host>(
    owner: crate::selected_history::Owner<'_, H>,
    language: shellboy_protocol::startup::UiLanguage,
    updates: &dyn super::UpdateTarget<H::Error, H::ContentFilterFacts>,
    request: crate::history_node::StreamRebase,
    width: u16,
) -> Result<(), H::Error> {
    let canonical = super::HistoryReader::new(owner, language, updates, width)
        .node(request.node_id.clone(), 0, &request.thread_id)
        .await?;
    let crate::history_node::StreamRebase {
        thread_id,
        generation,
        view_revision,
        node_id,
        source,
        anchor,
    } = request;
    let mapped =
        H::projection_work(move || corresponding_offset(&source, &canonical, anchor.char_offset))
            .await?;
    let (offset, note) = match mapped {
        Ok(offset) => (
            offset,
            crate::i18n::local!(
                language,
                "生成中の位置を確定本文と照合しました",
                "Matched the streaming position to the saved body"
            )
            .to_owned(),
        ),
        Err(reason) => (
            0,
            match language {
                shellboy_protocol::startup::UiLanguage::Ja => {
                    format!("{}。確定本文の先頭を表示しました", reason.message(language))
                }
                shellboy_protocol::startup::UiLanguage::En => format!(
                    "{}. Showing the beginning of the saved body",
                    reason.message(language)
                ),
            },
        ),
    };
    let anchor = shellboy_protocol::draft::ViewAnchor {
        node_id: Some(node_id),
        char_offset: offset,
    };
    super::HistoryReader::new(owner, language, updates, width)
        .rebase(
            &super::WindowReply::new(thread_id.clone(), generation, view_revision),
            anchor.clone(),
        )
        .await?;
    // The reader may relocate an off-path source or the user may have moved
    // since this request. Only its actually accepted anchor may receive notice.
    super::update(
        updates,
        UiUpdate::HistoryRebaseNotice {
            thread_id,
            generation,
            view_revision,
            anchor,
            message: note,
        },
    )
    .await;
    Ok(())
}

#[cfg(test)]
mod anchor_tests {
    use super::*;
    fn source(text: &str) -> UiNode {
        UiNode {
            presentation: crate::presentation::NodePresentation {
                kind: crate::presentation::PresentationKind::Assistant,
                ..Default::default()
            },
            text: text.into(),
            total_chars: text.chars().count(),
            ..Default::default()
        }
    }
    #[test]
    fn rebase_failures_are_localized_without_inspecting_user_text() {
        use shellboy_protocol::startup::UiLanguage;
        assert_eq!(
            RebaseFailure::DifferentBody.message(UiLanguage::Ja),
            "生成途中と確定本文が異なる"
        );
        assert_eq!(
            RebaseFailure::DifferentBody.message(UiLanguage::En),
            "The streamed and saved bodies differ"
        );
        assert_eq!(
            RebaseFailure::Ambiguous.message(UiLanguage::En),
            "The same body occurs multiple times; correspondence is ambiguous"
        );
    }
    #[test]
    fn exact_whole_body_and_unique_unicode_window_preserve_only_proven_positions() {
        let whole = source("あいうあいう");
        assert_eq!(corresponding_offset(&whole, &whole, 4), Ok(4));
        let canonical = source("前置き\n一意の本文\n末尾");
        let mut tail = source("一意の本文");
        tail.base_char_offset = 100;
        tail.total_chars = 200;
        assert_eq!(corresponding_offset(&tail, &canonical, 102), Ok(6));
        assert!(corresponding_offset(&tail, &canonical, 99).is_err());
        let repeated = source("あああ");
        let mut partial = source("ああ");
        partial.total_chars = 100;
        assert_eq!(
            corresponding_offset(&partial, &repeated, 1),
            Err(RebaseFailure::Ambiguous)
        );
    }
    #[test]
    fn reasoning_boundaries_different_final_text_and_incomplete_windows_are_not_guessed() {
        let mut streamed = source("考え回答");
        streamed.reasoning_ranges = vec![(0, 2)];
        let mut saved = streamed.clone();
        saved.reasoning_ranges = vec![(0, 3)];
        assert_eq!(
            corresponding_offset(&streamed, &saved, 2),
            Err(RebaseFailure::DifferentReasoning)
        );
        saved = source("考え\n回答");
        assert_eq!(
            corresponding_offset(&streamed, &saved, 2),
            Err(RebaseFailure::DifferentBody)
        );
        saved = source("別の最終本文");
        assert!(corresponding_offset(&streamed, &saved, 2).is_err());
        saved = streamed.clone();
        saved.total_chars += 1;
        assert_eq!(
            corresponding_offset(&streamed, &saved, 2),
            Err(RebaseFailure::CanonicalOutsideWindow)
        );
    }
}

#[cfg(test)]
mod reasoning_anchor_tests {
    use super::*;
    #[test]
    fn equal_reasoning_body_and_unique_shifted_range_preserve_the_unicode_anchor() {
        let source = UiNode {
            text: "考え回答".into(),
            total_chars: 4,
            reasoning_ranges: vec![(0, 2)],
            ..Default::default()
        };
        let mut canonical = source.clone();
        canonical.presentation.kind = crate::presentation::PresentationKind::Assistant;
        assert_eq!(corresponding_offset(&source, &canonical, 2), Ok(2));
        let source = UiNode {
            base_char_offset: 100,
            total_chars: 200,
            reasoning_ranges: vec![(100, 102)],
            ..source
        };
        canonical.text = "前置き考え回答末尾".into();
        canonical.total_chars = 9;
        canonical.reasoning_ranges = vec![(3, 5)];
        assert_eq!(corresponding_offset(&source, &canonical, 102), Ok(5));
    }
}
