//! Assemble bounded, positioned History pages before handing them to layout.
use crate::history_node::UiNode;
use shellboy_protocol::history_display::{
    HistoryDisplayOutline, HistoryDisplayPage, HistoryDisplayRange,
};
use shellboy_protocol::startup::UiLanguage;
use shellboy_protocol::wire_defaults::MAX_BODY_BYTES;

pub const PAGE_BYTES: usize = 8 * 1024;

#[derive(Debug, PartialEq, Eq)]
pub struct InvalidExtent;

pub struct DisplayExtent {
    pub kind: String,
    pub source_revision: i64,
    pub outline: HistoryDisplayOutline,
    pub text: String,
    pub range: HistoryDisplayRange,
    pub total_chars: u64,
    pub reasoning: Vec<HistoryDisplayRange>,
    pub output_limited: bool,
    pub received_recovery_wait: bool,
    end: u64,
}

impl DisplayExtent {
    pub fn new(
        kind: String,
        source_revision: i64,
        page: &HistoryDisplayPage,
        outline: HistoryDisplayOutline,
    ) -> Self {
        Self {
            kind,
            source_revision,
            outline,
            text: String::new(),
            range: page.extent.clone(),
            total_chars: page.total_chars,
            reasoning: Vec::new(),
            output_limited: page.output_limited,
            received_recovery_wait: page.received_recovery_wait,
            end: page.extent.start,
        }
    }

    pub fn push(
        &mut self,
        kind: &str,
        page: &HistoryDisplayPage,
        text: &str,
        more: bool,
    ) -> Result<(), InvalidExtent> {
        if text.len() > PAGE_BYTES {
            return Err(InvalidExtent);
        }
        self.push_extent(kind, page, text, more)
    }

    pub(crate) fn push_complete(
        &mut self,
        kind: &str,
        page: &HistoryDisplayPage,
        text: &str,
    ) -> Result<(), InvalidExtent> {
        self.push_extent(kind, page, text, false)
    }

    fn push_extent(
        &mut self,
        kind: &str,
        page: &HistoryDisplayPage,
        text: &str,
        more: bool,
    ) -> Result<(), InvalidExtent> {
        if self.kind != kind
            || self.range != page.extent
            || self.total_chars != page.total_chars
            || self.output_limited != page.output_limited
            || self.received_recovery_wait != page.received_recovery_wait
            || self.range.end > self.total_chars
            || self.end != page.page.start
            || page.page.start.checked_add(text.chars().count() as u64) != Some(page.page.end)
            || page.page.end > self.range.end
            || more != (page.page.end < self.range.end)
            || (more && text.is_empty())
            || self.text.len() + text.len() > MAX_BODY_BYTES as usize
        {
            return Err(InvalidExtent);
        }
        let mut previous = page.page.start;
        for range in &page.reasoning {
            if range.start < previous || range.start >= range.end || range.end > page.page.end {
                return Err(InvalidExtent);
            }
            previous = range.end;
        }
        for range in &page.reasoning {
            if let Some(last) = self.reasoning.last_mut()
                && last.end == range.start
            {
                last.end = range.end;
            } else {
                self.reasoning.push(range.clone());
            }
        }
        self.text.push_str(text);
        self.end = page.page.end;
        Ok(())
    }
}

pub fn validate_outline(
    extent: &HistoryDisplayRange,
    outline: &HistoryDisplayOutline,
) -> Result<(), InvalidExtent> {
    let in_extent = |range: &HistoryDisplayRange| {
        range.start >= extent.start && range.start < range.end && range.end <= extent.end
    };
    let mut previous = extent.start;
    for block in &outline.blocks {
        if !in_extent(&block.range) || block.range.start < previous {
            return Err(InvalidExtent);
        }
        previous = block.range.end;
    }
    if outline.links.iter().any(|link| !in_extent(&link.range)) {
        return Err(InvalidExtent);
    }
    Ok(())
}

impl DisplayExtent {
    pub fn project(&self) -> crate::presentation::NodePresentation {
        let mut projection = crate::presentation::project_display(
            &self.kind,
            &self.text,
            self.range.start as usize,
            &self.outline,
        );
        projection.output_limited = self.output_limited;
        projection
    }

    /// Client layout of one verified extent; only width and language are local.
    pub fn into_ui_node(self, node_id: String, width: u16, language: UiLanguage) -> UiNode {
        use shellboy_protocol::history_display::HistoryDisplayNode as Node;
        if matches!(self.outline.node, Node::HiddenAdmission) {
            return UiNode {
                node_id,
                role: "context".into(),
                ..Default::default()
            };
        }
        let reasoning_ranges = self
            .reasoning
            .iter()
            .map(|range| (range.start as usize, range.end as usize))
            .collect();
        let base_char_offset = self.range.start as usize;
        let total_chars = self.total_chars as usize;
        if matches!(self.outline.node, Node::Received) {
            return crate::received_projection::project(
                &self.kind,
                UiNode {
                    node_id,
                    text: self.text,
                    base_char_offset,
                    total_chars,
                    reasoning_ranges,
                    ..Default::default()
                },
                width,
                false,
                self.received_recovery_wait,
                language,
            );
        }
        let mut presentation = self.project();
        crate::presentation::render_markdown(&mut presentation, width.max(1));
        UiNode {
            presentation,
            node_id,
            role: node_role(&self.kind).into(),
            text: self.text,
            base_char_offset,
            total_chars,
            reasoning_ranges,
        }
    }
}

pub fn node_role(kind: &str) -> &'static str {
    match kind {
        "user" | "user_message" | "message" => "user",
        "tool_result" => "tool",
        "event" => "shellboy",
        // The model's saved context line (#183); not a transcript row.
        "context" => "context",
        "summary" | "compact_summary" => "summary",
        "spill" => "spill",
        _ => "assistant",
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tests {
    use super::*;

    fn outline() -> HistoryDisplayOutline {
        HistoryDisplayOutline {
            node: shellboy_protocol::history_display::HistoryDisplayNode::Ordinary,
            blocks: Vec::new(),
            fields: Vec::new(),
            links: Vec::new(),
            limited: false,
        }
    }

    fn page(start: u64, end: u64) -> HistoryDisplayPage {
        HistoryDisplayPage {
            outline: None,
            extent: HistoryDisplayRange { start: 40, end: 44 },
            page: HistoryDisplayRange { start, end },
            total_chars: 50,
            reasoning: vec![HistoryDisplayRange { start, end }],
            output_limited: false,
            received_recovery_wait: false,
        }
    }

    #[test]
    fn native_display_assembles_contiguous_unicode_and_reasoning_coordinates() {
        let first = page(40, 42);
        let mut extent = DisplayExtent::new("assistant_response".into(), 1, &first, outline());
        extent
            .push("assistant_response", &first, "a\u{1f980}", true)
            .unwrap();
        extent
            .push("assistant_response", &page(42, 44), "bc", false)
            .unwrap();
        assert_eq!(extent.text, "a\u{1f980}bc");
        assert_eq!(
            extent.reasoning,
            [HistoryDisplayRange { start: 40, end: 44 }]
        );
    }

    #[test]
    fn native_display_rejects_outline_outside_its_extent() {
        use shellboy_protocol::history_display::{HistoryDisplayBlock, HistoryDisplayRole};
        let mut outline = outline();
        let extent = HistoryDisplayRange { start: 14, end: 20 };
        for (start, end) in [(14, 16), (16, 20)] {
            outline.blocks.push(HistoryDisplayBlock {
                range: HistoryDisplayRange { start, end },
                role: HistoryDisplayRole::Prose,
                tool: None,
                event_kind: None,
                fields: Vec::new(),
            });
        }
        validate_outline(&extent, &outline).unwrap();
        outline.blocks[1].range.start = 15;
        assert_eq!(
            validate_outline(&extent, &outline).unwrap_err(),
            InvalidExtent
        );
        outline.blocks[1].range.start = 16;
        outline.blocks[1].range.end = 21;
        assert_eq!(
            validate_outline(&extent, &outline).unwrap_err(),
            InvalidExtent
        );
    }

    #[test]
    fn native_display_refuses_partial_or_discontinuous_extent() {
        let first = page(40, 42);
        let mut extent = DisplayExtent::new("assistant_response".into(), 1, &first, outline());
        assert_eq!(
            extent
                .push("assistant_response", &first, "ab", false)
                .unwrap_err(),
            InvalidExtent
        );
        extent
            .push("assistant_response", &first, "ab", true)
            .unwrap();
        assert_eq!(
            extent
                .push("assistant_response", &page(43, 44), "d", false)
                .unwrap_err(),
            InvalidExtent
        );
        assert_eq!(extent.text, "ab");
    }
}
