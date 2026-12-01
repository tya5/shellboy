pub(crate) fn title_text(text: &str) -> String {
    crate::plain_text::sanitize_plain(&text.replace('\r', "\n"), 0)
        .0
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Same normalization policy for CLI filtering and browser patch membership.
pub(crate) fn matches_filter(thread_id: &str, title: &str, cwd: &str, query: &str) -> bool {
    let needle = title_text(query).to_lowercase();
    needle.is_empty()
        || title_text(&format!("{thread_id} {title} {cwd}"))
            .to_lowercase()
            .contains(&needle)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pure_filter_matches_existing_normalization() {
        assert!(matches_filter(
            "id",
            "HELLO\n world",
            "/work",
            "hello world"
        ));
        assert!(matches_filter("id", "title", "/Mixed/Path", "mixed/path"));
        assert!(!matches_filter("id", "title", "/work", "absent"));
    }
}
