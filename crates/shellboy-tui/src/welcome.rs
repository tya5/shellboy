use crate::{
    text_width::{UnicodeWidthStr, glyphs},
    theme::Palette,
};
use ratatui::{
    style::{Modifier, Style},
    text::{Line, Span},
};
use shellboy_protocol::startup::UiLanguage;
use std::path::Path;
use unicode_segmentation::UnicodeSegmentation;

/// No filesystem observation: only settings and the worker-provided cwd are projected.
pub struct Welcome<'a> {
    pub setup: crate::setup_report::SetupReport,
    pub setup_language: UiLanguage,
    pub example: &'a str,
    pub language: UiLanguage,
    pub send_key: &'a str,
    pub newline_keys: &'a [String],
    pub model: Option<&'a str>,
    pub cwd: &'a Path,
    pub agents: &'a str,
    pub config_path: Option<&'a Path>,
    pub data_dir: Option<&'a Path>,
}

/// The complete product-version span rendered beside the Welcome logo.
pub fn version_banner() -> Span<'static> {
    Span::styled(
        concat!("shellboy ", env!("CARGO_PKG_VERSION")),
        Style::default().add_modifier(Modifier::BOLD),
    )
}

impl Welcome<'_> {
    pub fn lines(&self, palette: Palette, width: u16, height: u16) -> Vec<Line<'static>> {
        if !self.setup.missing.is_empty() {
            return self
                .setup
                .render(self.setup_language, Some(self.example))
                .lines()
                .map(|line| Line::from(crate::presentation::sanitize_plain(line, 0).0))
                .collect();
        }
        let (cwd_label, waiting, prompt) = match self.language {
            UiLanguage::Ja => ("作業場所: ", "取得待ち", "依頼を入力してください"),
            UiLanguage::En => ("Working directory: ", "Waiting", "Enter a request"),
        };
        let cwd = if self.cwd.as_os_str().is_empty() {
            waiting.to_owned()
        } else {
            fit(
                &self.cwd.to_string_lossy(),
                usize::from(width).saturating_sub(cwd_label.width()),
                true,
            )
        };
        if let Some(logo) = Logo::for_body(width, height) {
            return self.logo(logo, palette, width, waiting);
        }
        let bindings = match self.language {
            UiLanguage::Ja => glyphs::formatted!(
                "送信: {} · 改行: {}",
                "送信: {} | 改行: {}",
                self.send_key,
                self.newline_keys.join(" / ")
            ),
            UiLanguage::En => glyphs::formatted!(
                "Send: {} · Newline: {}",
                "Send: {} | Newline: {}",
                self.send_key,
                self.newline_keys.join(" / ")
            ),
        };
        vec![
            Line::from(Span::styled(
                prompt,
                Style::default().add_modifier(Modifier::BOLD),
            )),
            Line::from(bindings),
            Line::from(format!("{cwd_label}{cwd}")),
            Line::from(format!(
                "AGENTS: {}",
                fit(self.agents, usize::from(width).saturating_sub(8), true)
            )),
            Line::from(match (self.language, width >= 55) {
                (UiLanguage::Ja, true) => glyphs::select(
                    "/ コマンド · /image 画像を添付 · F1 操作ガイド",
                    "/ コマンド | /image 画像を添付 | F1 操作ガイド",
                ),
                (UiLanguage::Ja, false) => {
                    glyphs::select("/ コマンド · F1 操作ガイド", "/ コマンド | F1 操作ガイド")
                }
                (UiLanguage::En, true) => glyphs::select(
                    "/ Commands · /image Attach image · F1 Guide",
                    "/ Commands | /image Attach image | F1 Guide",
                ),
                (UiLanguage::En, false) => {
                    glyphs::select("/ Commands · F1 Guide", "/ Commands | F1 Guide")
                }
            }),
        ]
    }
}

/// ASCII logo: five rows of exactly `ASCII_LOGO_WIDTH` columns (the artwork is 39 wide because of the y descender), as fixed constants.
const ASCII_LOGO: [&str; 5] = [
    r" ___  _          _  _  _               ",
    r"/ __|| |_   ___ | || || |__  ___  _  _ ",
    r"\__ \| ' \ / -_)| || || '_ \/ _ \| || |",
    r"|___/|_||_|\___||_||_||_.__/\___/ \_, |",
    r"|____________________________________/ ",
];
const SHADOW_LOGO: [&str; 6] = [
    "█████╗██╗ ██╗█████╗██╗   ██╗   █████╗  ████╗ ██╗ ██╗",
    "██╔══╝██║ ██║██╔══╝██║   ██║   ██╔═██╗██╔═██╗██║ ██║",
    "█████╗██████║████╗ ██║   ██║   █████╔╝██║ ██║╚████╔╝",
    "╚══██║██╔═██║██╔═╝ ██║   ██║   ██╔═██╗██║ ██║ ╚██╔╝",
    "█████║██║ ██║█████╗█████╗█████╗█████╔╝╚████╔╝  ██║",
    "╚════╝╚═╝ ╚═╝╚════╝╚════╝╚════╝╚════╝  ╚═══╝   ╚═╝",
];
const LOGO_GAP: usize = 3;
const LOGO_MIN_INFO: usize = 22;
const LOGO_WIDTH: usize = 53;
const LOGO_MIN_WIDTH: u16 = (LOGO_WIDTH + LOGO_GAP + LOGO_MIN_INFO) as u16;
const LOGO_MIN_HEIGHT: u16 = SHADOW_LOGO.len() as u16 + 1;
const ASCII_LOGO_WIDTH: usize = 39;
const ASCII_MIN_WIDTH: u16 = (ASCII_LOGO_WIDTH + LOGO_GAP + LOGO_MIN_INFO) as u16;
const ASCII_MIN_HEIGHT: u16 = 7;

#[derive(Clone, Copy)]
enum Logo {
    Shadow,
    Ascii,
}

impl Logo {
    fn for_body(width: u16, height: u16) -> Option<Self> {
        if glyphs::narrow() && width >= LOGO_MIN_WIDTH && height >= LOGO_MIN_HEIGHT {
            Some(Self::Shadow)
        } else if width >= ASCII_MIN_WIDTH && height >= ASCII_MIN_HEIGHT {
            Some(Self::Ascii)
        } else {
            None
        }
    }

    fn artwork(self) -> (&'static [&'static str], usize) {
        match self {
            Self::Shadow => (&SHADOW_LOGO, LOGO_WIDTH),
            Self::Ascii => (&ASCII_LOGO, ASCII_LOGO_WIDTH),
        }
    }

    fn paint(self, art: &'static str, row: usize, palette: Palette) -> Vec<Span<'static>> {
        match self {
            Self::Ascii => vec![Span::styled(art, palette.live_work())],
            Self::Shadow => {
                let (face, shadow) = palette.welcome_logo_colors(row);
                art.chars()
                    .map(|cell| {
                        let style = match cell {
                            '█' => Style::default().fg(face),
                            ' ' => Style::default(),
                            _ => Style::default().fg(shadow),
                        };
                        Span::styled(cell.to_string(), style)
                    })
                    .collect()
            }
        }
    }
}

impl Welcome<'_> {
    fn logo(&self, logo: Logo, palette: Palette, width: u16, waiting: &str) -> Vec<Line<'static>> {
        let (art, logo_width) = logo.artwork();
        let info = usize::from(width) - logo_width - LOGO_GAP;
        let labels = match self.language {
            UiLanguage::Ja => ["モデル", "作業場所", "設定", "データ"],
            UiLanguage::En => ["model", "cwd", "config", "data"],
        };
        let label_width = labels.iter().map(|label| label.width()).max().unwrap_or(0) + 2;
        let muted = Style::default().fg(palette.muted());
        let row = |label: &str, value: String| {
            vec![
                Span::styled(
                    format!("{label}{}", " ".repeat(label_width - label.width())),
                    muted,
                ),
                Span::raw(value),
            ]
        };
        let room = info.saturating_sub(label_width);
        let path = |path: Option<&std::path::Path>| match path {
            Some(path) if !path.as_os_str().is_empty() => fit(&path.to_string_lossy(), room, true),
            Some(_) => waiting.to_owned(),
            None => "-".to_owned(),
        };
        let rows = [
            vec![version_banner()],
            row(labels[0], fit(self.model.unwrap_or("-"), room, false)),
            row(labels[1], path(Some(self.cwd))),
            row(labels[2], path(self.config_path)),
            row(labels[3], path(self.data_dir)),
        ];
        art.iter()
            .zip(rows.into_iter().map(Some).chain(std::iter::repeat(None)))
            .enumerate()
            .map(|(index, (&art, info_spans))| {
                let mut spans = logo.paint(art, index, palette);
                if let Some(info_spans) = info_spans {
                    spans.push(Span::raw(" ".repeat(logo_width - art.width() + LOGO_GAP)));
                    spans.extend(info_spans);
                }
                Line::from(spans)
            })
            .collect()
    }
}

pub fn fit(text: &str, width: usize, tail: bool) -> String {
    if width == 0 {
        return String::new();
    }
    let safe = crate::presentation::sanitize_plain(text, 0).0;
    let safe = safe.split_whitespace().collect::<Vec<_>>().join(" ");
    if safe.width() <= width {
        return safe;
    }
    let mut result = String::new();
    let mut cells = 1;
    let graphemes = safe.graphemes(true).collect::<Vec<_>>();
    if tail {
        for grapheme in graphemes.into_iter().rev() {
            if cells + grapheme.width() > width {
                break;
            }
            result.insert_str(0, grapheme);
            cells += grapheme.width();
        }
        format!("{}{result}", glyphs::ellipsis())
    } else {
        for grapheme in graphemes {
            if cells + grapheme.width() > width {
                break;
            }
            result.push_str(grapheme);
            cells += grapheme.width();
        }
        format!("{result}{}", glyphs::ellipsis())
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shadow_logo_preserves_the_approved_cells() {
        // FNV-1a over the frozen Issue artwork, without layout padding.
        let mut digest = 0xcbf29ce484222325u64;
        for byte in SHADOW_LOGO.join("\n").bytes() {
            digest = (digest ^ u64::from(byte)).wrapping_mul(0x100000001b3);
        }
        assert_eq!(digest, 0x484ef45ea12de143);
    }

    #[test]
    fn logo_rows_are_ascii_and_exactly_39_columns() {
        for row in ASCII_LOGO {
            assert!(row.is_ascii(), "{row}");
            assert_eq!(row.width(), 39, "{row:?}");
        }
    }
}
