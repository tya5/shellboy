//! Formatting shared by terminal rows and notice renderers.
pub fn render_outline_text(mut text: String, truncated: bool) -> String {
    if truncated {
        text.push_str(crate::text_width::glyphs::select("…", "..."));
    }
    text
}

pub fn short(text: &str, limit: usize) -> String {
    let bounded = shellboy_protocol::history_display::fields::short(text, limit);
    render_outline_text(bounded.text, bounded.truncated)
}

/// 999 -> `999`, 10200 -> `10.2K`, 140000 -> `140K`, 1200000 -> `1.2M` (floored).
pub fn compact_tokens(n: u64) -> String {
    fn scaled(n: u64, unit: u64, suffix: &str) -> String {
        let tenths = n / (unit / 10);
        if tenths >= 1000 || tenths.is_multiple_of(10) {
            format!("{}{suffix}", tenths / 10)
        } else {
            format!("{}.{}{suffix}", tenths / 10, tenths % 10)
        }
    }
    if n < 1000 {
        n.to_string()
    } else if n < 1_000_000 {
        scaled(n, 1000, "K")
    } else {
        scaled(n, 1_000_000, "M")
    }
}
