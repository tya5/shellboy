//! A single popup's budgeted Ratatui raster. Raw sources stay with owners.
use super::*;
use crate::ui::{HistoryLayoutCache, LayoutEntry, LayoutKey, LayoutValue};
use ratatui::{
    buffer::{Buffer, Cell},
    widgets::Widget,
};
use sha2::{Digest, Sha256};
use std::{
    hash::{Hash, Hasher},
    mem::size_of,
    sync::Arc,
};

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(in crate::ui) struct RasterKey {
    pub thread: Option<String>,
    source: [u8; 32],
    width: u16,
    terminal_width: Option<u8>,
    style: [u8; 32],
}

#[derive(Default, Debug)]
pub(in crate::ui) struct Reader {
    bounds: ReaderBounds,
    pin: Option<Arc<()>>,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::ui) struct ReaderBounds {
    pub total: usize,
    pub visible: u16,
    pub maximum: u16,
}

pub(in crate::ui) fn paint_id(source: impl Hash) -> [u8; 32] {
    #[derive(Default)]
    struct Fingerprint(Sha256);
    impl Hasher for Fingerprint {
        fn write(&mut self, bytes: &[u8]) {
            self.0.update(bytes);
        }
        fn finish(&self) -> u64 {
            unreachable!("raster keys use the full digest")
        }
    }
    let mut digest = Fingerprint::default();
    source.hash(&mut digest);
    digest.0.finalize().into()
}

impl Reader {
    pub fn clear(&mut self) {
        *self = Self::default();
    }
    pub fn bounds(&self) -> ReaderBounds {
        self.bounds
    }
    pub fn render_lines(
        &mut self,
        cache: &mut HistoryLayoutCache,
        frame: &mut Frame<'_>,
        area: Rect,
        requested: u16,
        source: ([u8; 32], Option<&str>),
        lines: impl FnOnce() -> Vec<Line<'static>>,
    ) -> u16 {
        self.render(
            cache,
            frame,
            reader_width(area),
            requested,
            source,
            || prepared_owned(lines()),
            |_, _| area,
        )
    }
    pub fn render_text(
        &mut self,
        cache: &mut HistoryLayoutCache,
        frame: &mut Frame<'_>,
        area: Rect,
        requested: u16,
        source: ([u8; 32], Option<&str>),
        text: &str,
    ) -> u16 {
        self.render_lines(cache, frame, area, requested, source, || {
            crate::presentation::sanitize_plain(text, 0)
                .0
                .lines()
                .map(|line| Line::from(line.to_owned()))
                .collect()
        })
    }
    #[allow(clippy::too_many_arguments)]
    pub fn render(
        &mut self,
        cache: &mut HistoryLayoutCache,
        frame: &mut Frame<'_>,
        width: u16,
        requested: u16,
        source: ([u8; 32], Option<&str>),
        prepare: impl FnOnce() -> Paragraph<'static>,
        area: impl FnOnce(&mut Frame<'_>, usize) -> Rect,
    ) -> u16 {
        self.clear();
        let (source, thread) = source;
        let thread_bytes = thread.map_or(0, str::len);
        let key = LayoutKey::Popup(RasterKey {
            thread: thread.map(str::to_owned),
            source,
            width,
            terminal_width: crate::ui::text_width::terminal_width_observation(),
            style: paint_id(normal_style()),
        });
        if cache.budget != 0
            && let Some(LayoutValue::Popup(raster, pin)) = cache.lookup(&key)
        {
            let total = usize::from(raster.area.height);
            let area = area(frame, total);
            self.pin = Some(pin.clone());
            let scroll = self.position(total, area, requested);
            copy_viewport(frame, area, raster, scroll);
            self.scrollbar(frame, area, scroll);
            return scroll;
        }
        #[cfg(test)]
        {
            cache.popup_builds += 1;
        }
        let paragraph = prepare().style(normal_style());
        let total = paragraph.line_count(width.max(1));
        let area = area(frame, total);
        if area.width == 0 || area.height == 0 {
            return 0;
        }
        let scroll = self.position(total, area, requested);
        let bytes = usize::from(width)
            .saturating_mul(total)
            .saturating_mul(size_of::<Cell>())
            .saturating_add(size_of::<LayoutEntry>() + size_of::<LayoutKey>() + thread_bytes + 128);
        if width != 0 && total != 0 && total <= usize::from(u16::MAX) && bytes <= cache.budget {
            let extent = Rect::new(0, 0, width, total as u16);
            let mut raster = Buffer::empty(extent);
            (&paragraph).render(extent, &mut raster);
            let bytes = raster.content.iter().fold(bytes, |total, cell| {
                total.saturating_add(cell.symbol().len().saturating_mul(2))
            });
            copy_viewport(frame, area, &raster, scroll);
            if bytes <= cache.budget {
                let pin = Arc::new(());
                self.pin = Some(pin.clone());
                cache.admit(key, LayoutValue::Popup(raster, pin), bytes, cache.budget);
            }
        } else {
            let extent = Rect::new(0, 0, width, area.height);
            let mut raster = Buffer::empty(extent);
            paragraph.scroll((scroll, 0)).render(extent, &mut raster);
            copy_viewport(frame, area, &raster, 0);
        }
        self.scrollbar(frame, area, scroll);
        scroll
    }
    fn position(&mut self, total: usize, area: Rect, requested: u16) -> u16 {
        let maximum = total
            .saturating_sub(usize::from(area.height))
            .min(u16::MAX.into()) as u16;
        self.bounds = ReaderBounds {
            total,
            visible: area.height,
            maximum,
        };
        requested.min(maximum)
    }
    fn scrollbar(&self, frame: &mut Frame<'_>, area: Rect, scroll: u16) {
        if self.bounds.total > usize::from(area.height) {
            scrollbar(frame, area, self.bounds.total, usize::from(scroll));
        }
    }
}
fn copy_viewport(frame: &mut Frame<'_>, area: Rect, raster: &Buffer, start: u16) {
    let extent = area.intersection(*frame.buffer_mut().area());
    let mut blank = Cell::EMPTY;
    blank.set_style(normal_style());
    for y in extent.top()..extent.bottom() {
        let row = start.saturating_add(y - area.top());
        for x in extent.left()
            ..area
                .left()
                .saturating_add(raster.area.width)
                .min(extent.right())
        {
            let cell = if row < raster.area.height {
                &raster[(x - area.left(), row)]
            } else {
                &blank
            };
            frame.buffer_mut()[(x, y)].clone_from(cell);
        }
    }
}
pub(in crate::ui) fn prepared_owned(mut lines: Vec<Line<'_>>) -> Paragraph<'_> {
    for line in &mut lines {
        crate::presentation::expand_tabs(line);
    }
    Paragraph::new(lines).wrap(Wrap { trim: false })
}
#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::{Terminal, backend::TestBackend};
    fn paint(
        cache: &mut HistoryLayoutCache,
        reader: &mut Reader,
        lines: &[Line<'static>],
        width: u16,
        height: u16,
        scroll: u16,
    ) -> (ratatui::buffer::Buffer, u16) {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        let mut actual = 0;
        terminal
            .draw(|frame| {
                actual = reader.render_lines(
                    cache,
                    frame,
                    frame.area(),
                    scroll,
                    (paint_id(("test", lines)), None),
                    || lines.to_vec(),
                )
            })
            .unwrap();
        (terminal.backend().buffer().clone(), actual)
    }
    #[test]
    fn cached_styled_rows_match_existing_reader_unicode_tabs_and_end_clamping() {
        let lines = vec![
            Line::from(vec![
                Span::styled(
                    "英語 mixed 日本語\tlong words",
                    Style::default().fg(theme::ATTENTION),
                ),
                Span::raw(" next"),
                Span::styled("  ", Style::default().bg(theme::ATTENTION)),
            ]),
            Line::from(""),
            Line::from("last row"),
        ];
        for width in [8, 20, 80] {
            for requested in [0, 1, 3, u16::MAX] {
                let mut cache = HistoryLayoutCache {
                    budget: 8 * 1024 * 1024,
                    ..Default::default()
                };
                let mut reader = Reader::default();
                let mut zero_reader = Reader::default();
                let (cached, position) =
                    paint(&mut cache, &mut reader, &lines, width, 4, requested);
                let (hit, hit_position) =
                    paint(&mut cache, &mut reader, &lines, width, 4, requested);
                assert_eq!((hit, hit_position), (cached.clone(), position));
                let mut uncached = HistoryLayoutCache::default();
                let (miss, miss_position) =
                    paint(&mut uncached, &mut zero_reader, &lines, width, 4, requested);
                assert_eq!((miss, miss_position), (cached.clone(), position));
                assert_eq!(zero_reader.bounds(), reader.bounds());
                let mut terminal = Terminal::new(TestBackend::new(width, 4)).unwrap();
                let mut expected = 0;
                terminal
                    .draw(|frame| {
                        expected = super::super::reader(frame, frame.area(), &lines, requested)
                    })
                    .unwrap();
                assert_eq!(position, expected, "width {width}, scroll {requested}");
                assert_eq!(
                    &cached,
                    terminal.backend().buffer(),
                    "width {width}, scroll {requested}"
                );
            }
        }
    }
    #[test]
    fn small_and_zero_budgets_still_scroll_to_original_tail() {
        let mut lines = vec![Line::from("x".repeat(120_000))];
        lines.push(Line::from("original tail"));
        for budget in [0, 1024] {
            let mut cache = HistoryLayoutCache {
                budget,
                ..Default::default()
            };
            let mut reader = Reader::default();
            let (_, first) = paint(&mut cache, &mut reader, &lines, 80, 12, 0);
            let (last, end) = paint(&mut cache, &mut reader, &lines, 80, 12, u16::MAX);
            assert_eq!(first, 0);
            assert!(end > first);
            let text: String = last.content.iter().map(|cell| cell.symbol()).collect();
            assert!(text.contains("original tail"));
        }
    }
}
