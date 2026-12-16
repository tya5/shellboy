//! Display-only palette shared by UI drawing and worker-generated Markdown styles.
use ratatui::style::Color;
use shellboy_protocol::{input_source::InputSource, startup::PaletteMode};

// The terminal foreground remains readable on both light and dark backgrounds.
// Hierarchy uses labels, spacing and markers; muted text must remain readable.
pub const TEXT: Color = Color::Reset;
pub const MUTED: Color = Color::Reset;
pub const EMPHASIS: Color = Color::Reset;
pub const DEFAULT_BACKGROUND: Color = Color::Reset;

pub const ACCENT: Color = Color::Cyan;
pub const ATTENTION: Color = Color::LightRed;
pub const WARNING: Color = Color::LightYellow;
pub const SUCCESS: Color = Color::LightGreen;
pub const SECTION_HEADING: Color = Color::LightCyan;
pub const GROUP_HEADING: Color = Color::LightBlue;
pub const REPLACEMENT: Color = Color::LightBlue;
pub const TOOL: Color = Color::Cyan;
pub const USER_MARKER: Color = Color::Cyan;
pub const ASSISTANT_MARKER: Color = Color::LightBlue;
pub const LINK: Color = Color::LightBlue;
// Inline links use the terminal foreground and underline; explicit URL rows use LINK.
pub const MARKDOWN_LINK: Color = Color::Reset;
pub const SELECTION_FOREGROUND: Color = Color::Cyan;
pub const SELECTION_BACKGROUND: Color = Color::Rgb(32, 44, 58);

// These are a paired code surface, independent of the terminal background.
// Syntax highlighting remains in the OSS Markdown renderer's bundled theme.
pub const CODE_LABEL: Color = Color::Cyan;
pub const CODE_TEXT: Color = Color::Rgb(208, 214, 223);
pub const CODE_BACKGROUND: Color = Color::Rgb(30, 34, 40);
pub const CODE_CAPTION: Color = Color::Rgb(137, 151, 169);
// Private non-RGB marker stripped before drawing; never a link or source character.
pub const COPY_DECORATION: Color = Color::Indexed(252);
pub const ACTIVITY_HIGHLIGHT: Color = Color::LightCyan;
pub fn activity_pulse(level: f64) -> Color {
    Color::Rgb(
        (65.0 + 95.0 * level) as u8,
        (125.0 + 105.0 * level) as u8,
        (150.0 + 95.0 * level) as u8,
    )
}

pub const CONTENT_INSET: u16 = 1;
pub fn conversation_content(area: ratatui::layout::Rect) -> ratatui::layout::Rect {
    area.inner(ratatui::layout::Margin {
        horizontal: CONTENT_INSET,
        vertical: 1,
    })
}
pub fn header_content(area: ratatui::layout::Rect) -> ratatui::layout::Rect {
    area.inner(ratatui::layout::Margin {
        horizontal: CONTENT_INSET,
        vertical: 0,
    })
}

/// Immutable process-local capabilities; no terminal probing or runtime I/O.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Palette {
    choice: PaletteMode,
    no_color: bool,
    rich: bool,
}
impl Palette {
    pub fn from_capabilities(choice: PaletteMode, no_color: bool, rich: bool) -> Self {
        Self {
            choice,
            no_color,
            rich,
        }
    }
    pub fn plain(self) -> bool {
        self.no_color
    }
    pub fn live_work(self) -> ratatui::style::Style {
        use ratatui::style::{Modifier, Style};
        if self.no_color || !self.rich {
            return Style::default().add_modifier(Modifier::BOLD);
        }
        Style::default().fg(match self.choice {
            PaletteMode::Dark => Color::Indexed(45),
            PaletteMode::Light => Color::Indexed(24),
        })
    }
    /// The dim half of the owned-work heading blink (#90). `NO_COLOR` has no
    /// brightness to change, so the heading stays static there.
    pub fn live_work_dim(self) -> Option<ratatui::style::Style> {
        use ratatui::style::{Modifier, Style};
        if self.no_color {
            return None;
        }
        if !self.rich {
            return Some(Style::default().add_modifier(Modifier::DIM));
        }
        Some(Style::default().fg(match self.choice {
            PaletteMode::Dark => Color::Indexed(30),
            PaletteMode::Light => Color::Indexed(110),
        }))
    }
    pub fn live_work_content(self) -> ratatui::style::Style {
        use ratatui::style::Style;
        if self.no_color || !self.rich {
            return Style::default();
        }
        Style::default().fg(match self.choice {
            PaletteMode::Dark => Color::Indexed(223),
            PaletteMode::Light => Color::Indexed(58),
        })
    }
    pub(crate) fn welcome_logo_colors(self, row: usize) -> (Color, Color) {
        if self.no_color || !self.rich {
            return (Color::Reset, Color::Reset);
        }
        // The sixth row has only shadow; the five face colors match the
        // approved reference's row interpolation.
        let (gradient, shadow) = match self.choice {
            PaletteMode::Dark => (
                [
                    (170, 245, 220),
                    (145, 223, 220),
                    (120, 202, 220),
                    (95, 181, 220),
                    (70, 160, 220),
                ],
                Color::Rgb(60, 130, 115),
            ),
            PaletteMode::Light => (
                [
                    (30, 160, 130),
                    (28, 140, 135),
                    (27, 120, 140),
                    (26, 100, 145),
                    (25, 80, 150),
                ],
                Color::Rgb(120, 170, 160),
            ),
        };
        let face = gradient
            .get(row)
            .map_or(Color::Reset, |&(r, g, b)| Color::Rgb(r, g, b));
        (face, shadow)
    }

    pub fn muted(self) -> Color {
        if self.no_color || !self.rich {
            return Color::Reset;
        }
        match self.choice {
            PaletteMode::Dark => Color::Indexed(245),
            PaletteMode::Light => Color::Indexed(239),
        }
    }
    pub fn header(self) -> ratatui::style::Style {
        use ratatui::style::{Modifier, Style};
        if self.no_color || !self.rich {
            return Style::default().add_modifier(Modifier::BOLD | Modifier::UNDERLINED);
        }
        match self.choice {
            PaletteMode::Dark => Style::default()
                .fg(Color::Indexed(252))
                .bg(Color::Indexed(234)),
            PaletteMode::Light => Style::default()
                .fg(Color::Indexed(234))
                .bg(Color::Indexed(252)),
        }
    }
    pub fn user_band(self, source: InputSource) -> ratatui::style::Style {
        use ratatui::style::{Modifier, Style};
        if self.no_color {
            return Style::default();
        }
        if !self.rich {
            return Style::default().add_modifier(Modifier::REVERSED);
        }
        let human = source == InputSource::Human;
        match self.choice {
            PaletteMode::Dark => Style::default()
                .fg(Color::Indexed(252))
                .bg(Color::Indexed(if human { 236 } else { 235 })),
            PaletteMode::Light => Style::default()
                .fg(Color::Indexed(234))
                .bg(Color::Indexed(if human { 254 } else { 253 })),
        }
    }
    pub fn history_focus(self) -> ratatui::style::Style {
        use ratatui::style::{Modifier, Style};
        if self.no_color || !self.rich {
            return Style::default().add_modifier(Modifier::BOLD);
        }
        Style::default().bg(match self.choice {
            PaletteMode::Dark => Color::Indexed(238),
            PaletteMode::Light => Color::Indexed(251),
        })
    }
    pub fn interactive(self) -> ratatui::style::Style {
        use ratatui::style::{Modifier, Style};
        let style = Style::default().add_modifier(Modifier::BOLD | Modifier::UNDERLINED);
        if self.no_color || !self.rich {
            style
        } else {
            style.fg(match self.choice {
                PaletteMode::Dark => Color::Indexed(45),
                PaletteMode::Light => Color::Indexed(24),
            })
        }
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod palette_tests {
    use super::*;
    use ratatui::style::{Modifier, Style};
    #[test]
    fn dark_light_surfaces_and_plain_reverse_fallback_are_explicit() {
        let dark = Palette::from_capabilities(PaletteMode::Dark, false, true);
        let light = Palette::from_capabilities(PaletteMode::Light, false, true);
        assert_ne!(dark.header().bg, dark.user_band(InputSource::Human).bg);
        assert_ne!(light.header().bg, light.user_band(InputSource::Human).bg);
        assert_ne!(
            dark.user_band(InputSource::Human).bg,
            light.user_band(InputSource::Human).bg
        );
        assert_ne!(
            dark.user_band(InputSource::Human).bg,
            dark.user_band(InputSource::Parent).bg
        );
        let reverse = Palette::from_capabilities(PaletteMode::Dark, false, false);
        assert!(
            reverse
                .user_band(InputSource::Human)
                .add_modifier
                .contains(Modifier::REVERSED)
        );
        assert_ne!(reverse.header(), reverse.user_band(InputSource::Human));
        for mode in [PaletteMode::Dark, PaletteMode::Light] {
            let plain = Palette::from_capabilities(mode, true, true);
            assert!(plain.plain());
            assert_eq!(plain.user_band(InputSource::Human), Style::default());
            assert_eq!(plain.muted(), Color::Reset);
            assert!(plain.header().fg.is_none() && plain.header().bg.is_none());
            assert!(plain.interactive().fg.is_none() && plain.interactive().bg.is_none());
        }
    }
}
