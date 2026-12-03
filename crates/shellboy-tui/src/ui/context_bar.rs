use crate::{
    render_text::compact_tokens,
    text_width::{UnicodeWidthStr, glyphs},
};
use shellboy_protocol::startup::UiLanguage;

/// Provider-reported tokens of the latest adopted attempt; `None` is unknown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ContextUsage {
    pub input_tokens: Option<u64>,
    pub cached_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
}

#[derive(Clone, Copy, Debug)]
pub struct ContextBar {
    pub usage: ContextUsage,
    pub auto_at: u64,
}

impl ContextBar {
    /// Input is at least 80% of an enabled threshold.
    pub fn warn(&self) -> bool {
        self.auto_at > 0
            && self
                .usage
                .input_tokens
                .is_some_and(|input| u128::from(input) * 100 >= u128::from(self.auto_at) * 80)
    }
    fn variants(&self, plain: bool, language: UiLanguage) -> Vec<String> {
        let u = &self.usage;
        let mark = if plain && self.warn() { "!" } else { "" };
        if u.input_tokens.is_none() && u.output_tokens.is_none() && u.cached_tokens.is_none() {
            return vec![format!(
                "{mark}{}{}",
                glyphs::select("↑", "^"),
                glyphs::select("—", "-")
            )];
        }
        let show = |v: Option<u64>| v.map_or(glyphs::select("—", "-").to_owned(), compact_tokens);
        let up = format!("{mark}{}{}", glyphs::select("↑", "^"), show(u.input_tokens));
        let up_limit = if self.auto_at > 0 {
            format!("{up}/{}", compact_tokens(self.auto_at))
        } else {
            up.clone()
        };
        let down = format!("{}{}", glyphs::select("↓", "v"), show(u.output_tokens));
        let cache = match (u.cached_tokens, u.input_tokens) {
            (Some(cached), Some(input)) if input > 0 => {
                let percent = ((u128::from(cached) * 100 + u128::from(input) / 2)
                    / u128::from(input))
                .min(100);
                Some(match language {
                    UiLanguage::Ja => format!("キャッシュ{percent}%"),
                    UiLanguage::En => format!("Cache {percent}%"),
                })
            }
            _ => None,
        };
        let mut out = Vec::new();
        if let Some(cache) = cache {
            out.push(format!("{up_limit} {down} {cache}"));
        }
        out.push(format!("{up_limit} {down}"));
        out.push(up_limit.clone());
        out.push(up);
        out.dedup();
        out
    }
    /// Drop order on narrow widths: cache, output, denominator, then input.
    pub fn text_for(&self, width: usize, plain: bool, language: UiLanguage) -> Option<String> {
        self.variants(plain, language)
            .into_iter()
            .find(|text| text.width() <= width)
    }
}
