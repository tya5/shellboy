//! The bounded chooser projection of a canonical source supplied by Core.
#[derive(Clone, Debug)]
pub struct CopyBlock {
    pub index: usize,
    pub chars: usize,
    pub preview: String,
}
#[derive(Clone, Debug)]
pub struct CopyOffer {
    pub source_hash: String,
    pub blocks: Vec<CopyBlock>,
}
pub const BLOCKS: usize = 128;

pub fn summaries(text: &str) -> Option<Vec<CopyBlock>> {
    let mut blocks = Vec::new();
    for block in crate::markdown::markdown_code_blocks(text) {
        if blocks.len() == BLOCKS {
            return None;
        }
        blocks.push(CopyBlock {
            index: blocks.len(),
            chars: block.text.chars().count(),
            preview: shellboy_protocol::plain_text::sanitize_plain(
                &block
                    .text
                    .lines()
                    .next()
                    .unwrap_or("")
                    .chars()
                    .take(80)
                    .collect::<String>(),
                0,
            )
            .0,
        });
    }
    Some(blocks)
}
