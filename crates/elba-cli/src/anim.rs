use crate::theme::{blend, ThemeCtx};
use ratatui::text::{Line, Span};

/// Logo, character for character from Delta (logo_obs.py).
pub const LOGO: [&str; 11] = [
    "EEEEEEEEEEEEEE    LL                 BBBBBBBBBB           AAAAAAAAAAAAA ",
    "                  LL                          BB         AA           AA",
    "                  LL                           BB                       ",
    "                  LL                          BB                        ",
    "EEEEEEEEEEEEEE    LL                 BBBBBBBBBB          AAAAAAAAAAAAAAA",
    "                  LL                 BB       BB         AA           AA",
    "                  LL                 BB        BB        AA           AA",
    "                  LL                 BB          BB      AA           AA",
    "                  LL                 BB           BB     AA           AA",
    "                  LL                 BB          BB      AA           AA",
    "EEEEEEEEEEEEEE    LLLLLLLLLLLLLLL    BBBBBBBBBBBB        AA           AA",
];

/// The four first-start lines, in order.
pub const SAY: [&str; 4] = [
    "Your data is kept confidential through Elba.",
    "Only you know your service passwords.",
    "Your notes will remain secret.",
    "The files will be hidden under lock and key.",
];

pub const SAY_PREFIX: &str = " ELBA/SAY ~E ";

pub const SWEEP_SECS: f32 = 1.8;
const CPS: f32 = 38.0; // typed characters per second
const PAUSE: f32 = 0.55;

pub fn logo_width() -> usize {
    LOGO.iter().map(|l| l.chars().count()).max().unwrap_or(0)
}

/// Draw the logo at time `t` (seconds since start). The laser sweeps the glyph cells in
/// reading order; faint dots mark the cells still to come, the head is a bright block and
/// freshly lit cells cool from white to the accent colour.
pub fn logo_lines(t: f32, th: &ThemeCtx) -> Vec<Line<'static>> {
    let w = logo_width();
    let total: usize = LOGO.iter().map(|l| l.chars().filter(|c| *c != ' ').count()).sum();
    // 0.25 s of ghost dots first, then the laser; +40 cells lets the last ones cool down
    let p = ((t - 0.25).max(0.0) / (SWEEP_SECS - 0.25) * (total as f32 + 40.0)).max(0.0);
    let mut n = 0usize;
    let mut lines = Vec::new();
    for row in LOGO.iter() {
        let mut spans: Vec<Span<'static>> = Vec::new();
        let chars: Vec<char> = row.chars().chain(std::iter::repeat(' ')).take(w).collect();
        for ch in chars {
            if ch == ' ' {
                spans.push(Span::raw(" "));
                continue;
            }
            let age = p - n as f32;
            n += 1;
            let span = if age < 0.0 {
                if t > 0.12 {
                    Span::styled("\u{b7}", th.s(blend(th.pal.a3, th.pal.bg, 0.55)))
                } else {
                    Span::raw(" ")
                }
            } else if age < 1.5 {
                Span::styled("\u{2588}", th.s(th.pal.a4))
            } else if age < 6.0 {
                Span::styled(ch.to_string(), th.s(th.pal.a4))
            } else if age < 40.0 {
                Span::styled(ch.to_string(), th.s(blend(th.pal.a4, th.pal.a5, (age - 6.0) / 34.0)))
            } else {
                Span::styled(ch.to_string(), th.s(th.pal.a5))
            };
            spans.push(span);
        }
        lines.push(Line::from(spans));
    }
    lines
}

/// How much of each SAY line is visible at `t` seconds after the lines start.
/// Returns (visible char count, active) per line.
pub fn say_progress(t: f32) -> Vec<(usize, bool)> {
    let mut start = 0.0f32;
    let mut out = Vec::new();
    for line in SAY.iter() {
        let len = line.chars().count();
        let type_start = start + PAUSE;
        let dur = len as f32 / CPS;
        let vis = if t <= type_start { 0 } else { (((t - type_start) * CPS) as usize).min(len) };
        let active = t > start && vis < len;
        out.push((vis, active));
        start = type_start + dur;
    }
    out
}

pub fn say_total() -> f32 {
    let mut start = 0.0f32;
    for line in SAY.iter() {
        start += PAUSE + line.chars().count() as f32 / CPS;
    }
    start + 0.4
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
