use ratatui::{
    style::Style,
    text::{Line, Span},
};

pub fn hanging_wrap(lines: Vec<Line<'static>>, width: u16) -> Vec<Line<'static>> {
    use crate::text_width::UnicodeWidthStr;
    use ratatui::{
        buffer::Buffer,
        layout::Rect,
        widgets::{Paragraph, Widget, Wrap},
    };
    let mut out = Vec::new();
    for mut line in lines {
        crate::presentation::expand_tabs(&mut line);
        if line.width() <= usize::from(width) {
            out.push(line);
            continue;
        }
        let paragraph = Paragraph::new(vec![line]).wrap(Wrap { trim: false });
        let height = paragraph.line_count(width).min(u16::MAX as usize) as u16;
        let area = Rect::new(0, 0, width, height);
        let mut buffer = Buffer::empty(area);
        paragraph.render(area, &mut buffer);
        for y in 0..height {
            let mut spans: Vec<Span<'static>> = Vec::new();
            let mut x = 0;
            let mut row_width = 0;
            while x < width {
                let cell = &buffer[(x, y)];
                let symbol = cell.symbol();
                let symbol_width = symbol.width().max(1);
                // Ratatui can place a wide glyph in the last cell of a wrapped row.
                if row_width > 0 && row_width + symbol_width > usize::from(width) {
                    out.push(Line::from(std::mem::take(&mut spans)));
                    row_width = 0;
                }
                row_width += symbol_width;
                if let Some(last) = spans.last_mut().filter(|last| last.style == cell.style()) {
                    last.content.to_mut().push_str(symbol);
                } else {
                    spans.push(Span::styled(symbol.to_owned(), cell.style()));
                }
                x += symbol.width().max(1) as u16;
            }
            if let Some(last) = spans.last_mut() {
                last.content = last.content.trim_end().to_owned().into();
            }
            out.push(Line::from(spans));
        }
    }
    out
}

pub fn indented_wrap(lines: Vec<Line<'static>>, width: u16) -> Vec<Line<'static>> {
    // Reserve two cells for a wide grapheme when the viewport is very narrow.
    let indent = width.saturating_sub(2).min(2);
    hanging_wrap(lines, width.saturating_sub(indent).max(1))
        .into_iter()
        .map(|mut line| {
            if line.width() > 0 && indent > 0 {
                let style = line
                    .spans
                    .first()
                    .map_or(line.style, |span| line.style.patch(span.style));
                line.spans
                    .insert(0, Span::styled(" ".repeat(indent as usize), style));
            }
            line
        })
        .collect()
}

pub fn borrowed<'a>(lines: &'a [Line<'static>]) -> Vec<Line<'a>> {
    lines
        .iter()
        .map(|l| Line {
            style: l.style,
            alignment: l.alignment,
            spans: l
                .spans
                .iter()
                .map(|s| {
                    Span::styled(
                        s.content.as_ref(),
                        Style {
                            underline_color: None,
                            ..s.style
                        },
                    )
                })
                .collect(),
        })
        .collect()
}
