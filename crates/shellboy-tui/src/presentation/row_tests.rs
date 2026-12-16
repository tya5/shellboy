use super::rows::*;
use crate::text_width::UnicodeWidthStr;
use crate::theme;
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn outside_window_notice_has_language_specific_copy() {
    assert!(
        notice_source_outside_window(shellboy_protocol::startup::UiLanguage::Ja)
            .contains("元のtool行")
    );
    let english = notice_source_outside_window(shellboy_protocol::startup::UiLanguage::En);
    assert!(english.contains("Original tool row") && english.is_ascii());
}
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn row_kind_labels_follow_ui_language_without_changing_marks_or_order() {
    use shellboy_protocol::startup::UiLanguage;
    for kind in RowKind::ALL {
        let (mark, ja, _) = kind.spec();
        let english = crate::presentation::messages::row_label(kind, UiLanguage::En);
        let japanese = crate::presentation::messages::row_label(kind, UiLanguage::Ja);
        assert!(!english.is_empty(), "{kind:?}");
        assert_eq!(japanese, ja, "{kind:?}");
        assert_ne!(english, japanese, "{kind:?}");
        assert_eq!(kind.mark(), mark, "{kind:?}");
    }
}
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn marks_are_one_column_even_with_cjk_width_rules() {
    for kind in RowKind::ALL {
        let (mark, label, _) = kind.spec();
        assert_eq!(mark.width(), 1);
        assert_eq!(mark.width_cjk(), 1);
        assert!(
            mark.chars()
                .all(|value| !matches!(value, '\u{fe0f}' | '\u{200d}')
                    && !('\u{1f000}'..='\u{1faff}').contains(&value)
                    && !crate::text_width::is_emoji_variation_base(value))
        );
        assert!(!label.is_empty());
    }
    for mark in EXTERNAL_MARK_CANDIDATES {
        assert_eq!(mark.width(), 1);
        assert_eq!(mark.width_cjk(), 1);
        assert_ne!(mark, RowKind::Human.mark());
    }
    assert_eq!(RowKind::External.mark(), "⇥");
    assert_eq!(RowKind::External.spec().1, "外から");
    assert_eq!(RowKind::External.mark().width_cjk(), 1);
    assert_ne!(RowKind::Running.mark(), RowKind::Unknown.mark());
    for frames in SPINNER_CANDIDATES {
        assert!(frames.len() >= 4);
        for frame in frames {
            assert_eq!(frame.chars().count(), 1, "{frame}");
            assert_eq!(frame.width(), 1, "{frame}");
            assert_eq!(frame.width_cjk(), 1, "{frame}");
        }
    }
    assert_ne!(RowKind::Notice.mark(), RowKind::Parent.mark());
}
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn metadata_is_muted_except_attention_and_unchanged_without_color() {
    use shellboy_protocol::startup::PaletteMode;
    for mode in [PaletteMode::Dark, PaletteMode::Light] {
        let palette = theme::Palette::from_capabilities(mode, false, true);
        for kind in RowKind::ALL {
            let expected = if matches!(kind, RowKind::Failure | RowKind::Cancelled) {
                theme::ATTENTION
            } else {
                palette.muted()
            };
            assert_eq!(kind.metadata_color(palette), expected);
            let plain = theme::Palette::from_capabilities(mode, true, true);
            assert_eq!(kind.metadata_color(plain), theme::MUTED);
        }
    }
}
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn dense_tools_and_unlike_boundaries_share_one_rule() {
    assert!(!blank_between(RowGroup::Tool, RowGroup::Tool));
    assert!(blank_between(RowGroup::Body, RowGroup::Tool));
    assert!(blank_between(RowGroup::Tool, RowGroup::Body));
    assert!(blank_between(RowGroup::Notice, RowGroup::Tool));
}
