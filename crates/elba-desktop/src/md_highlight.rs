//! Markdown colours for the note editor. The rules are in `elba_app::markdown`; this only
//! turns them into the text editor's highlighter interface and the Delta palette.
//! The editor can colour and change the weight of text but not its size, so a heading is
//! bold and coloured rather than bigger.
use crate::theme::{self, a2, a3, a4, bg, blue, lav, mint};
use elba_app::markdown::{self, Span};
use iced::advanced::text::highlighter::{self, Format};
use iced::font::Weight;
use iced::{Color, Font};
use std::ops::Range;

#[derive(Clone, PartialEq)]
pub struct Settings;

pub struct MdHighlighter {
    /// For each line seen so far: is a fenced code block open when that line starts?
    open: Vec<bool>,
    line: usize,
}

impl highlighter::Highlighter for MdHighlighter {
    type Settings = Settings;
    type Highlight = Span;
    type Iterator<'a> = std::vec::IntoIter<(Range<usize>, Span)>;

    fn new(_: &Settings) -> Self {
        MdHighlighter { open: vec![false], line: 0 }
    }

    fn update(&mut self, _: &Settings) {
        self.open.truncate(1);
        self.line = 0;
    }

    fn change_line(&mut self, line: usize) {
        self.line = self.line.min(line);
        self.open.truncate(self.line + 1);
    }

    fn highlight_line(&mut self, line: &str) -> Self::Iterator<'_> {
        let start = self.open.get(self.line).copied().unwrap_or(false);
        let (spans, next) = markdown::highlight_line(line, start);
        self.line += 1;
        self.open.truncate(self.line);
        self.open.push(next);
        spans.into_iter()
    }

    fn current_line(&self) -> usize {
        self.line
    }
}

fn dim() -> Color {
    theme::mix(bg(), a3(), 0.75)
}

fn bold(base: Font) -> Font {
    Font { weight: Weight::Bold, ..base }
}

/// Colour and weight for one kind of span.
pub fn format(span: &Span, _theme: &iced::Theme) -> Format<Font> {
    let plex = Font::with_name("IBM Plex Mono");
    let (color, font) = match span {
        Span::Heading(1) => (mint(), Some(bold(plex))),
        Span::Heading(_) => (lav(), Some(bold(plex))),
        Span::Marker => (dim(), None),
        Span::Bold => (a4(), Some(bold(plex))),
        Span::Italic => (a2(), None),
        Span::Code => (mint(), None),
        Span::Link => (theme::mix(blue(), a4(), 0.55), None),
        Span::LinkUrl => (a3(), None),
        Span::Quote => (a3(), None),
        Span::ListMark => (blue(), Some(bold(plex))),
        Span::CheckOpen => (lav(), Some(bold(plex))),
        Span::CheckDone => (mint(), Some(bold(plex))),
        Span::Done => (dim(), None),
        Span::Rule => (dim(), None),
        Span::Fence => (theme::mix(mint(), a3(), 0.5), None),
    };
    Format { color: Some(color), font }
}
