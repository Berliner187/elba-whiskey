//! The ELBA logo, character for character from the terminal version, with the laser sweep.
use crate::theme::{mix, A3, A4, BG, MINT};
use iced::Color;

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

pub const SWEEP_SECS: f32 = 1.8;

/// One cell: the character to draw and its colour.
pub type Cell = (char, Color);

/// Logo at `t` seconds. Letters are lit in reading order by a laser head; unlit cells are
/// faint dots, lit cells cool from white to mint. At `t >= SWEEP_SECS + 1.0` it is final.
pub fn frame(t: f32) -> Vec<Vec<Cell>> {
    let total: usize = LOGO.iter().map(|l| l.chars().filter(|c| *c != ' ').count()).sum();
    let p = ((t - 0.25).max(0.0) / (SWEEP_SECS - 0.25) * (total as f32 + 40.0)).max(0.0);
    let ghost = mix(A3, BG, 0.55);
    let mut n = 0usize;
    LOGO.iter()
        .map(|row| {
            row.chars()
                .map(|ch| {
                    if ch == ' ' {
                        return (' ', BG);
                    }
                    let age = p - n as f32;
                    n += 1;
                    if age < 0.0 {
                        if t > 0.12 { ('\u{b7}', ghost) } else { (' ', BG) }
                    } else if age < 1.5 {
                        ('\u{2588}', A4)
                    } else if age < 6.0 {
                        (ch, A4)
                    } else if age < 40.0 {
                        (ch, mix(A4, MINT, (age - 6.0) / 34.0))
                    } else {
                        (ch, MINT)
                    }
                })
                .collect()
        })
        .collect()
}

pub fn is_done(t: f32) -> bool {
    t >= SWEEP_SECS + 1.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(f: &[Vec<Cell>]) -> Vec<String> {
        f.iter().map(|r| r.iter().map(|c| c.0).collect()).collect()
    }

    #[test]
    fn final_frame_is_the_exact_logo() {
        assert_eq!(text(&frame(SWEEP_SECS + 1.0)), LOGO.map(String::from));
    }

    #[test]
    fn first_frame_shows_no_letters() {
        let all: String = text(&frame(0.0)).concat();
        assert!(!all.contains(['E', 'L', 'B', 'A']));
    }
}
