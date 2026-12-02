//! Bounded display labels; command admission remains in Core.
pub const MAX_CHARS: usize = 80;

pub fn label(raw: Option<&str>) -> Option<String> {
    let safe = crate::plain_text::sanitize_plain(raw?, 0)
        .0
        .replace(['\n', '\r', '\t', '\u{2028}', '\u{2029}'], " ");
    let safe = safe.trim();
    (!safe.is_empty()).then(|| safe.chars().take(MAX_CHARS).collect())
}
