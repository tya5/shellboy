use crate::presentation::NodePresentation;
use shellboy_protocol::draft::ViewAnchor;

/// One bounded, transient source window used only to verify a completion anchor.
#[derive(Clone, Debug)]
pub struct StreamRebase {
    pub thread_id: String,
    pub generation: u64,
    pub view_revision: u64,
    pub node_id: String,
    pub source: UiNode,
    pub anchor: ViewAnchor,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct UiNode {
    pub node_id: String,
    pub role: String,
    pub text: String,
    pub base_char_offset: usize,
    pub total_chars: usize,
    #[serde(default)]
    pub reasoning_ranges: Vec<(usize, usize)>,
    #[serde(default)]
    pub presentation: NodePresentation,
}
impl UiNode {
    pub fn tool_stub(&self) -> Option<Self> {
        let blocks = self
            .presentation
            .blocks
            .iter()
            .filter_map(|block| {
                Some(crate::presentation::PresentationBlock {
                    kind: block.kind.clone(),
                    tool: Some(block.tool.clone()?),
                    ..Default::default()
                })
            })
            .collect::<Vec<_>>();
        let notice_fields = self
            .presentation
            .fields
            .iter()
            .filter(|f| f.key.starts_with("/ui_notice/"))
            .cloned()
            .collect::<Vec<_>>();
        if blocks.is_empty() && notice_fields.is_empty() {
            return None;
        }
        Some(Self {
            node_id: self.node_id.clone(),
            role: self.role.clone(),
            text: String::new(),
            base_char_offset: 0,
            total_chars: 0,
            reasoning_ranges: vec![],
            presentation: NodePresentation {
                kind: self.presentation.kind.clone(),
                title: if notice_fields.is_empty() {
                    String::new()
                } else {
                    self.presentation.title.clone()
                },
                blocks,
                fields: notice_fields,
                ..Default::default()
            },
        })
    }
    pub fn refresh_tools(&mut self, source: &Self) -> bool {
        if self.node_id != source.node_id {
            return false;
        }
        let old = self
            .presentation
            .fields
            .iter()
            .filter(|f| f.key.starts_with("/ui_notice/"))
            .collect::<Vec<_>>();
        let incoming = source
            .presentation
            .fields
            .iter()
            .filter(|f| f.key.starts_with("/ui_notice/"))
            .collect::<Vec<_>>();
        let has_notice = !old.is_empty() || !incoming.is_empty();
        let mut changed = old != incoming;
        if has_notice {
            let current = &mut self.presentation.ui_messages;
            let next = &source.presentation.ui_messages;
            if current.notice != next.notice || current.source_error != next.source_error {
                current.notice.clone_from(&next.notice);
                current.source_error.clone_from(&next.source_error);
                changed = true;
            }
        }
        if old != incoming {
            self.presentation
                .fields
                .retain(|f| !f.key.starts_with("/ui_notice/"));
            self.presentation
                .fields
                .extend(incoming.into_iter().cloned());
        }
        if changed {
            self.presentation.bound_metadata();
        }
        for block in &mut self.presentation.blocks {
            if let Some(tool) = &mut block.tool
                && let Some(incoming) = source
                    .presentation
                    .blocks
                    .iter()
                    .filter_map(|block| block.tool.as_ref())
                    .find(|next| next.call_id == tool.call_id)
                && tool != incoming
            {
                *tool = incoming.clone();
                changed = true;
            }
        }
        // A paused source keeps its canonical body/offsets. Adopt only the
        // bounded per-call display tail and facts returned by the same reader.
        for marker in source
            .presentation
            .fields
            .iter()
            .filter(|field| field.key.starts_with("/ui_raw_stream_preview/"))
        {
            let call = marker
                .key
                .strip_prefix("/ui_raw_stream_preview/")
                .expect("filtered marker");
            let old_count = self.presentation.fields.len();
            self.presentation
                .fields
                .retain(|field| field.key != format!("/ui_raw_stream_preview_error/{call}"));
            changed |= old_count != self.presentation.fields.len();
            let Some(incoming) = source
                .presentation
                .blocks
                .iter()
                .filter_map(|block| block.tool.as_ref())
                .find(|tool| tool.call_id == call)
            else {
                continue;
            };
            let matching = |block: &crate::presentation::PresentationBlock| {
                block
                    .tool
                    .as_ref()
                    .is_some_and(|tool| tool.call_id == call && tool.group_id == incoming.group_id)
            };
            let Some(origin) = self
                .presentation
                .blocks
                .iter()
                .find(|block| matching(block))
            else {
                continue;
            };
            let span = (origin.source_start, origin.source_end);
            let mut replacements = source
                .presentation
                .blocks
                .iter()
                .filter(|block| {
                    matching(block)
                        && block.kind == crate::presentation::BlockKind::ToolResult
                        && block.stream.is_some()
                        && !block.source_exact
                })
                .cloned()
                .map(|mut block| {
                    block.source_start = span.0;
                    block.source_end = span.1;
                    block
                })
                .collect::<Vec<_>>();
            let current = self
                .presentation
                .blocks
                .iter()
                .filter(|block| {
                    matching(block) && block.kind == crate::presentation::BlockKind::ToolResult
                })
                .collect::<Vec<_>>();
            if current == replacements.iter().collect::<Vec<_>>() {
                continue;
            }
            let old = std::mem::take(&mut self.presentation.blocks);
            let mut inserted = false;
            for block in old {
                let matches = matching(&block);
                if !(matches && block.kind == crate::presentation::BlockKind::ToolResult) {
                    self.presentation.blocks.push(block);
                }
                if matches && !inserted {
                    self.presentation.blocks.append(&mut replacements);
                    inserted = true;
                }
            }
            changed = true;
        }
        for field in source.presentation.fields.iter().filter(|field| {
            field.key.starts_with("/ui_raw_stream_preview/")
                || field.key.starts_with("/ui_raw_stream_preview_error/")
        }) {
            if let Some(existing) = self
                .presentation
                .fields
                .iter_mut()
                .find(|existing| existing.key == field.key)
            {
                if existing != field {
                    *existing = field.clone();
                    changed = true;
                }
            } else {
                self.presentation.fields.push(field.clone());
                changed = true;
            }
        }
        if changed {
            self.presentation.projection_stamp = None;
            self.presentation.bound_metadata();
        }
        changed
    }
    pub fn same_projection(&self, other: &Self) -> bool {
        self.node_id == other.node_id
            && self.presentation.projection_stamp.is_some()
            && self.presentation.projection_stamp == other.presentation.projection_stamp
    }
    /// A failed repeat read must not shrink a paused viewport's known preview.
    /// Keep only the bounded display copy, while publishing the latest read error.
    pub fn preserve_preview_on_transient_failure(&mut self, previous: &mut Self) {
        use crate::presentation::{BlockKind, OutputStream, PresentationKind};
        let verified = |block: &crate::presentation::PresentationBlock| {
            block.kind == BlockKind::ToolResult
                && matches!(
                    block.stream,
                    Some(OutputStream::Stdout | OutputStream::Stderr)
                )
        };
        if self.node_id != previous.node_id
            || self.text != previous.text
            || self.base_char_offset != previous.base_char_offset
            || self.total_chars != previous.total_chars
            || self.presentation.kind != PresentationKind::ToolResult
            || previous.presentation.kind != PresentationKind::ToolResult
            || !previous.presentation.blocks.iter().any(verified)
            || self.presentation.blocks.iter().any(verified)
            || !self.presentation.fields.iter().any(|field| {
                field.key == "/ui_raw_stream_preview_error" && field.value == "IoFailed"
            })
        {
            return;
        }
        self.presentation.projection_stamp = None;
        self.presentation.blocks = std::mem::take(&mut previous.presentation.blocks);
        self.presentation.links = std::mem::take(&mut previous.presentation.links);
        self.presentation.details_omitted |= previous.presentation.details_omitted;
        self.presentation.metadata_limited |= previous.presentation.metadata_limited;
        self.presentation.body_omitted_chars = previous.presentation.body_omitted_chars;
        if let Some(note) = self
            .presentation
            .fields
            .iter_mut()
            .find(|field| field.key == "/ui_raw_stream_preview")
        {
            note.value = "保持済みの表示用コピーを継続表示。今回のraw再取得はIoFailed。現在のraw可用性は未確認。".into();
        }
    }
    pub fn metadata_bytes(&self) -> usize {
        std::mem::size_of::<Self>()
            .saturating_add(self.node_id.capacity())
            .saturating_add(self.role.capacity())
    }
    pub fn evict_body(&mut self) {
        self.text = String::new();
        self.reasoning_ranges = Vec::new();
        let kind = self.presentation.kind.clone();
        let event_class = self.presentation.event_class;
        let read_revision = self.presentation.read_revision;
        self.presentation.clear();
        self.presentation.kind = kind;
        self.presentation.event_class = event_class;
        self.presentation.read_revision = read_revision;
        self.presentation.body_evicted = true;
    }
    pub fn cached_bytes(&self) -> usize {
        self.presentation
            .retained_bytes()
            .saturating_sub(std::mem::size_of::<NodePresentation>())
            .saturating_add(self.text.capacity())
            .saturating_add(
                self.reasoning_ranges
                    .capacity()
                    .saturating_mul(std::mem::size_of::<(usize, usize)>()),
            )
    }
}
