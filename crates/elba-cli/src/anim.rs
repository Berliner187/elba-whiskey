use crate::theme::{blend, ThemeCtx};
use elba_app::art::{self, Cell, Tone};
use ratatui::text::{Line, Span};

// The artwork and its timing are shared with the desktop app (`elba_app::art`).
#[allow(unused_imports)] // `say_total` is used by the tests
pub use elba_app::art::{say_progress, say_total, HELLO_SECS, LOGO, SAY, SAY_PREFIX, SWEEP_SECS};

#[cfg(test)]
pub fn logo_width() -> usize {
    art::width(&LOGO)
}

fn lines(frame: Vec<Vec<Cell>>, th: &ThemeCtx) -> Vec<Line<'static>> {
    frame
        .into_iter()
        .map(|row| {
            Line::from(
                row.into_iter()
                    .map(|c| match c.tone {
                        Tone::Blank => Span::raw(" "),
                        Tone::Ghost => Span::styled(c.ch.to_string(), th.s(blend(th.pal.a3, th.pal.bg, 0.55))),
                        Tone::Head | Tone::White => Span::styled(c.ch.to_string(), th.s(th.pal.a4)),
                        Tone::Cool(k) => Span::styled(c.ch.to_string(), th.s(blend(th.pal.a4, th.pal.a5, k))),
                        Tone::Accent => Span::styled(c.ch.to_string(), th.s(th.pal.a5)),
                    })
                    .collect::<Vec<_>>(),
            )
        })
        .collect()
}

/// Draw the logo at time `t` (seconds since its sweep started). The laser sweeps the glyph
/// cells in reading order; faint dots mark the cells still to come, the head is a bright
/// block and freshly lit cells cool from white to the accent colour.
pub fn logo_lines(t: f32, th: &ThemeCtx) -> Vec<Line<'static>> {
    lines(art::logo(t), th)
}

/// The HELLO greeting at `t` seconds since the first-start intro began.
pub fn hello_lines(t: f32, th: &ThemeCtx) -> Vec<Line<'static>> {
    lines(art::hello(t), th)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{preset, ThemeCtx};

    fn text(lines: &[Line]) -> Vec<String> {
        lines.iter().map(|l| l.spans.iter().map(|s| s.content.as_ref()).collect()).collect()
    }

    #[test]
    fn final_frame_is_the_exact_logo() {
        let th = ThemeCtx::new(preset("Delta"), true);
        let got = text(&logo_lines(SWEEP_SECS + 1.0, &th));
        let w = logo_width();
        for (g, want) in got.iter().zip(LOGO.iter()) {
            assert_eq!(g, &format!("{want:<w$}"));
        }
    }

    #[test]
    fn early_frame_hides_letters() {
        let th = ThemeCtx::new(preset("Delta"), true);
        let got = text(&logo_lines(0.0, &th)).join("");
        assert!(!got.contains('E') && !got.contains('L') && !got.contains('B') && !got.contains('A'));
    }

    #[test]
    fn four_lines_in_order_and_typed_progressively() {
        assert_eq!(SAY.len(), 4);
        assert_eq!(SAY[0], "Your data is kept confidential through Elba.");
        assert_eq!(SAY[3], "The files will be hidden under lock and key.");
        let mid = say_progress(say_total() / 2.0);
        assert!(mid[0].0 == SAY[0].len() && mid[3].0 == 0);
        let end = say_progress(say_total());
        assert!(end.iter().zip(SAY.iter()).all(|((v, a), s)| *v == s.len() && !*a));
    }
}
