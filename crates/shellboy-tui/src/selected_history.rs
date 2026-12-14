//! Selected-instance reads and finite History hydration over the injected host.
use crate::history_extent::{DisplayExtent, PAGE_BYTES, validate_outline};
use crate::host::Host;
use shellboy_protocol::{
    Command,
    command_args::{
        ConversationObserveArgs, HistoryDisplayPosition, HistoryDisplayRead,
        HistoryDisplaySelection, HistoryReadArgs, HistoryWindowArgs, PaintedReply,
    },
    history_reply::{
        ConversationObservation, HistoryBody, HistorySnippet, HistoryWindow,
        HistoryWindowObservation,
    },
    states::ErrorCode,
    wire_defaults::MAX_BODY_BYTES,
};
use std::{marker::PhantomData, path::Path};

// A page can end up to three bytes early at a UTF-8 boundary.
const MAX_PAGES: usize = (MAX_BODY_BYTES as usize).div_ceil(PAGE_BYTES - 3);

pub struct Owner<'a, H> {
    pub data_dir: &'a Path,
    pub instance: &'a str,
    host: PhantomData<fn() -> H>,
}

impl<H> Clone for Owner<'_, H> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<H> Copy for Owner<'_, H> {}

impl<'a, H: Host> Owner<'a, H> {
    pub fn new(data_dir: &'a Path, instance: &'a str) -> Self {
        Self {
            data_dir,
            instance,
            host: PhantomData,
        }
    }

    pub async fn call<T: serde::de::DeserializeOwned>(
        &self,
        command: Command,
    ) -> Result<T, H::Error> {
        H::selected_call(self.data_dir, self.instance, command).await
    }

    pub async fn window(&self, mut args: HistoryWindowArgs) -> Result<HistoryWindow, H::Error> {
        args.include_observation = true;
        let thread = args.thread_id.clone();
        let window: HistoryWindow = self.call(Command::HistoryWindow(args)).await?;
        if window.thread_id != thread || window.observation.is_none() {
            return Err(invalid_response::<H>());
        }
        Ok(window)
    }

    pub(crate) async fn conversation(
        &self,
        args: HistoryWindowArgs,
        painted: Option<PaintedReply>,
        anchor_offset: Option<u64>,
    ) -> Result<ConversationObservation, H::Error> {
        let thread = args.thread_id;
        let observed: ConversationObservation = self
            .call(Command::ConversationObserve(ConversationObserveArgs {
                display: Some(shellboy_protocol::command_args::SelectedDisplayArgs {
                    anchor_offset,
                }),
                thread_id: thread.clone(),
                observe_node_ids: args.observe_node_ids,
                ordinal: args.ordinal,
                node_id: args.node_id,
                expect_node_id: args.expect_node_id,
                before: args.before,
                after: args.after,
                painted,
            }))
            .await?;
        if observed.instance_id != self.instance
            || observed.window.thread_id != thread
            || !observed
                .window
                .observation
                .as_ref()
                .is_some_and(|facts| facts.read_sequence == observed.read_sequence)
        {
            return Err(invalid_response::<H>());
        }
        Ok(observed)
    }

    /// One fenced window, then each node's extent at that selection revision,
    /// keeping the window's mutable facts from the same owner observation.
    pub async fn selected(
        &self,
        mut args: HistoryWindowArgs,
        expected_revision: Option<u64>,
        keep: impl FnOnce(&[HistorySnippet]) -> std::ops::Range<usize>,
        position: impl Fn(&HistorySnippet) -> HistoryDisplayPosition,
    ) -> Result<SelectedWindow, H::Error> {
        args.include_observation = true;
        args.include_placement = true;
        let thread = args.thread_id.clone();
        let result: shellboy_protocol::history_reply::HistoryWindowResult =
            self.call(Command::HistoryWindow(args)).await?;
        let window = result.window;
        if window.thread_id != thread
            || !result
                .placement
                .as_ref()
                .zip(window.observation.as_ref())
                .is_some_and(|(placement, observation)| {
                    placement.instance_id == self.instance
                        && placement.read_sequence == observation.read_sequence
                })
        {
            return Err(invalid_response::<H>());
        }

        self.hydrate_window(window, expected_revision, keep, position)
            .await
    }

    pub(crate) async fn hydrate_window(
        &self,
        mut window: HistoryWindow,
        expected_revision: Option<u64>,
        keep: impl FnOnce(&[HistorySnippet]) -> std::ops::Range<usize>,
        position: impl Fn(&HistorySnippet) -> HistoryDisplayPosition,
    ) -> Result<SelectedWindow, H::Error> {
        if expected_revision.is_some_and(|revision| window.revision != revision) {
            return Err(H::error(
                ErrorCode::CursorExpired,
                "Selected history source changed",
            ));
        }
        let revision = window.revision;
        let selection = HistoryDisplaySelection {
            thread_id: window.thread_id,
        };
        // Hydrate only the kept contiguous part; the observation is unchanged.
        let kept = keep(&window.items);
        if kept.start > kept.end || kept.end > window.items.len() {
            return Err(invalid_response::<H>());
        }
        let mut nodes = Vec::with_capacity(kept.len());
        for source in window.items.drain(kept) {
            if source.selection.thread_id != selection.thread_id
                || source.selection.ordinal >= window.total
                || nodes.last().is_some_and(|node: &SelectedNode| {
                    node.source.selection.ordinal.checked_add(1) != Some(source.selection.ordinal)
                })
            {
                return Err(invalid_response::<H>());
            }
            let display = self
                .display(&source.node_id, Some(selection.clone()), position(&source))
                .await?;
            if display.kind != source.kind
                || display.source_revision != source.provenance.source_revision
            {
                return Err(H::error(
                    ErrorCode::CursorExpired,
                    "Selected history source changed",
                ));
            }
            nodes.push(SelectedNode { source, display });
        }
        Ok(SelectedWindow {
            revision,
            total: window.total,
            observation: window
                .observation
                .take()
                .ok_or_else(invalid_response::<H>)?,
            nodes,
        })
    }

    /// One positioned node by ID, plus the selected window's facts for it. A
    /// received response is never on a path: its observation is the selected
    /// tail's, which orders the install but has no facts for it. Any other
    /// node must still be on the selected path.
    pub async fn node(
        &self,
        thread_id: &str,
        node_id: &str,
        position: HistoryDisplayPosition,
    ) -> Result<(DisplayExtent, HistoryWindowObservation), H::Error> {
        use shellboy_protocol::history_display::HistoryDisplayNode as Node;
        let display = self.display(node_id, None, position).await?;
        let received = matches!(display.outline.node, Node::Received);
        let mut window = self
            .window(HistoryWindowArgs {
                include_placement: false,
                outstanding_operation_ids: Vec::new(),
                terminal_reply_id: None,
                thread_id: thread_id.to_owned(),
                include_observation: true,
                observe_node_ids: Vec::new(),
                items: false,
                ordinal: None,
                node_id: (!received).then(|| node_id.to_owned()),
                expect_node_id: None,
                before: 0,
                after: 0,
                excerpt_chars: 0,
            })
            .await?;
        if !received {
            match window.items.as_slice() {
                [item] if item.node_id == node_id => {
                    if item.kind != display.kind
                        || item.provenance.source_revision != display.source_revision
                    {
                        return Err(H::error(
                            ErrorCode::CursorExpired,
                            "Selected history source changed",
                        ));
                    }
                }
                _ => return Err(invalid_response::<H>()),
            }
        }
        let observation = window
            .observation
            .take()
            .ok_or_else(invalid_response::<H>)?;
        Ok((display, observation))
    }

    pub async fn display(
        &self,
        node_id: &str,
        selection: Option<HistoryDisplaySelection>,
        position: HistoryDisplayPosition,
    ) -> Result<DisplayExtent, H::Error> {
        let mut args = HistoryReadArgs {
            excerpt_chars: None,
            node_ids: None,
            display: Some(HistoryDisplayRead {
                position,
                selection,
            }),
            end_message_only: false,
            parts: false,
            node_id: node_id.to_owned(),
            limit_bytes: PAGE_BYTES as u32,
            cursor: None,
            encoding: "UTF-8".into(),
        };
        let mut extent: Option<DisplayExtent> = None;
        for _ in 0..MAX_PAGES {
            let body: HistoryBody = self.call(Command::HistoryRead(args.clone())).await?;
            if body.node_id != node_id {
                return Err(invalid_response::<H>());
            }
            let mut page = body.display.ok_or_else(invalid_response::<H>)?;
            let display = match &mut extent {
                Some(display) if display.source_revision != body.provenance.source_revision => {
                    return Err(H::error(
                        ErrorCode::CursorExpired,
                        "Selected history source changed",
                    ));
                }
                Some(display) if page.outline.is_none() => display,
                Some(_) => return Err(invalid_response::<H>()),
                None => {
                    let outline = page.outline.take().ok_or_else(invalid_response::<H>)?;
                    validate_outline(&page.extent, &outline)
                        .map_err(|_| invalid_response::<H>())?;
                    extent.insert(DisplayExtent::new(
                        body.kind.clone(),
                        body.provenance.source_revision,
                        &page,
                        outline,
                    ))
                }
            };
            let more = body.next_cursor.is_some();
            display
                .push(&body.kind, &page, &body.text, more)
                .map_err(|_| invalid_response::<H>())?;
            if !more {
                return Ok(extent.expect("page installed"));
            }
            if body.next_cursor == args.cursor {
                return Err(invalid_response::<H>());
            }
            args.cursor = body.next_cursor;
        }
        Err(invalid_response::<H>())
    }
}

impl SelectedNode {
    pub(crate) fn from_display(
        source: HistorySnippet,
        display: shellboy_protocol::history_reply::SelectedHistoryDisplay,
    ) -> Option<Self> {
        let mut page = display.projection;
        let outline = page.outline.take()?;
        validate_outline(&page.extent, &outline).ok()?;
        let mut extent = DisplayExtent::new(
            source.kind.clone(),
            source.provenance.source_revision,
            &page,
            outline,
        );
        extent
            .push_complete(&source.kind, &page, &display.text)
            .ok()?;
        Some(Self {
            source,
            display: extent,
        })
    }
}

impl SelectedWindow {
    pub(crate) fn from_display(
        mut window: HistoryWindow,
        display: Vec<shellboy_protocol::history_reply::SelectedHistoryDisplay>,
    ) -> Option<Self> {
        if window.items.len() != display.len() {
            return None;
        }
        let mut nodes = Vec::with_capacity(display.len());
        for (source, display) in window.items.drain(..).zip(display) {
            if source.selection.thread_id != window.thread_id
                || source.selection.ordinal >= window.total
                || nodes.last().is_some_and(|node: &SelectedNode| {
                    node.source.selection.ordinal.checked_add(1) != Some(source.selection.ordinal)
                })
            {
                return None;
            }
            nodes.push(SelectedNode::from_display(source, display)?);
        }
        Some(Self {
            revision: window.revision,
            total: window.total,
            observation: window.observation?,
            nodes,
        })
    }
}

pub struct SelectedWindow {
    pub revision: u64,
    pub total: u64,
    pub observation: HistoryWindowObservation,
    pub nodes: Vec<SelectedNode>,
}

pub struct SelectedNode {
    pub source: HistorySnippet,
    pub display: DisplayExtent,
}

pub fn invalid_response<H: Host>() -> H::Error {
    H::error(
        ErrorCode::ProtocolMismatch,
        "Invalid selected history response",
    )
}
