//! A single popup's budgeted Ratatui raster. Raw sources stay with owners.
use super::*;
use ratatui::{
    buffer::{Buffer, Cell},
    widgets::Widget,
};
use std::mem::size_of;
#[derive(Default, Debug)]
pub struct Reader {
    bounds: ReaderBounds,
    raster: Option<(Buffer, usize)>,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ReaderBounds {
    pub total: usize,
    pub visible: u16,
    pub maximum: u16,
}

impl Reader {
    pub fn clear(&mut self) {
        *self = Self::default();
    }
    pub fn layout_bytes(&self) -> usize {
        self.raster.as_ref().map_or(0, |(_, bytes)| *bytes)
    }
    pub fn bounds(&self) -> ReaderBounds {
        self.bounds
    }
    pub fn render_lines(
        &mut self,
        budget: usize,
        frame: &mut Frame<'_>,
        area: Rect,
        requested: u16,

        lines: impl FnOnce() -> Vec<Line<'static>>,
    ) -> u16 {
        self.render(
            budget,
            frame,
            reader_width(area),
            requested,
            || prepared_owned(lines()),
            |_, _| area,
        )
    }
    pub fn render_text(
        &mut self,
        budget: usize,
        frame: &mut Frame<'_>,
        area: Rect,
        requested: u16,

        text: &str,
    ) -> u16 {
        self.render_lines(budget, frame, area, requested, || {
            shellboy_protocol::plain_text::sanitize_plain(text, 0)
                .0
                .lines()
                .map(|line| Line::from(line.to_owned()))
                .collect()
        })
    }
    #[allow(clippy::too_many_arguments)]
    pub fn render(
        &mut self,
        budget: usize,
        frame: &mut Frame<'_>,
        width: u16,
        requested: u16,

        prepare: impl FnOnce() -> Paragraph<'static>,
        area: impl FnOnce(&mut Frame<'_>, usize) -> Rect,
    ) -> u16 {
        let paragraph = prepare().style(normal_style());
        let total = paragraph.line_count(width.max(1));
        let area = area(frame, total);
        if area.width == 0 || area.height == 0 {
            self.clear();
            return 0;
        }
        let scroll = self.position(total, area, requested);
        let extent = Rect::new(0, 0, width, area.height);
        let mut raster = self.raster.take().map_or_else(
            || Buffer::empty(extent),
            |(mut raster, _)| {
                raster.resize(extent);
                raster.reset();
                raster
            },
        );
        paragraph.scroll((scroll, 0)).render(extent, &mut raster);
        copy_viewport(frame, area, &raster);
        let bytes = raster.content.iter().fold(
            size_of::<Buffer>() + raster.content.capacity() * size_of::<Cell>(),
            |bytes, cell| bytes.saturating_add(cell.symbol().len().saturating_mul(2)),
        );
        if bytes <= budget {
            self.raster = Some((raster, bytes));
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
fn copy_viewport(frame: &mut Frame<'_>, area: Rect, raster: &Buffer) {
    let extent = area.intersection(*frame.buffer_mut().area());
    let mut blank = Cell::EMPTY;
    blank.set_style(normal_style());
    for y in extent.top()..extent.bottom() {
        let row = y - area.top();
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
pub fn prepared_owned(mut lines: Vec<Line<'_>>) -> Paragraph<'_> {
    for line in &mut lines {
        crate::presentation::expand_tabs(line);
    }
    Paragraph::new(lines).wrap(Wrap { trim: false })
}
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::{Terminal, backend::TestBackend};
    fn paint(
        budget: usize,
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
                actual = reader.render_lines(budget, frame, frame.area(), scroll, || lines.to_vec())
            })
            .unwrap();
        (terminal.backend().buffer().clone(), actual)
    }
    #[test]
    fn viewport_rows_match_existing_reader_unicode_tabs_and_end_clamping() {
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
                let mut reader = Reader::default();
                let mut zero_reader = Reader::default();
                let (cached, position) =
                    paint(8 * 1024 * 1024, &mut reader, &lines, width, 4, requested);
                let (miss, miss_position) = paint(0, &mut zero_reader, &lines, width, 4, requested);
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
            let mut reader = Reader::default();
            let (_, first) = paint(budget, &mut reader, &lines, 80, 12, 0);
            let (last, end) = paint(budget, &mut reader, &lines, 80, 12, u16::MAX);
            assert_eq!(first, 0);
            assert!(end > first);
            let text: String = last.content.iter().map(|cell| cell.symbol()).collect();
            assert!(text.contains("original tail"));
        }
    }
}
